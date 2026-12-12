//! Remote media fetching — near-verbatim port of the old Tauri `lib.rs`
//! command, with a hard 30s timeout (fixes L4) and no base64.

use std::io::Read;
use std::time::Duration;

use crate::model::{extension_from_mime, timestamp_ms};

pub struct RemoteMedia {
    pub filename: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";
const ACCEPT: &str = "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8";

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .user_agent(USER_AGENT)
        .build()
}

fn request(agent: &ureq::Agent, url: &str, referer: &str) -> Result<(String, Vec<u8>), String> {
    let resp = agent
        .get(url)
        .set("Referer", referer)
        .set("Accept", ACCEPT)
        .set("Sec-Fetch-Dest", "image")
        .set("Sec-Fetch-Mode", "no-cors")
        .set("Sec-Fetch-Site", "cross-site")
        .call()
        .map_err(|e| format!("Failed to fetch remote media: {e}"))?;
    let content_type = resp
        .header("Content-Type")
        .unwrap_or("image/jpeg")
        .to_string();
    let mut bytes = Vec::new();
    let mut reader = resp.into_reader();
    reader
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading remote media stream: {e}"))?;
    Ok((content_type, bytes))
}

fn referer_for(url: &str) -> String {
    if url.contains("pinimg.com") || url.contains("pinterest.com") {
        "https://www.pinterest.com/".to_string()
    } else if let Ok(parsed) = url::Url::parse(url) {
        format!("{}://{}/", parsed.scheme(), parsed.host_str().unwrap_or(""))
    } else {
        "https://www.google.com/".to_string()
    }
}

fn upgrade_pinterest(url: &str) -> String {
    if url.contains("i.pinimg.com") {
        url.replace("/236x/", "/736x/").replace("/474x/", "/736x/")
    } else {
        url.to_string()
    }
}

pub fn fetch_remote_media(mut url: String) -> Result<RemoteMedia, String> {
    url = upgrade_pinterest(&url);
    let referer = referer_for(&url);
    let agent = agent();

    let (mut content_type, mut bytes) = request(&agent, &url, &referer)?;

    if content_type.contains("text/html") {
        let html = String::from_utf8_lossy(&bytes).to_string();
        let target = extract_og_image(&html, &url).ok_or_else(|| {
            "Dropped web link is a webpage without a detectable image preview".to_string()
        })?;
        let target = upgrade_pinterest(&target);
        let img_referer = referer_for(&target);
        let (ct, body) = request(&agent, &target, &img_referer)?;
        content_type = ct;
        bytes = body;
    }

    let clean_mime = content_type
        .split(';')
        .next()
        .unwrap_or("image/jpeg")
        .trim()
        .to_string();
    let ext = extension_from_mime(&clean_mime);
    let filename = format!("web_media_{}.{}", timestamp_ms(), ext);
    Ok(RemoteMedia {
        filename,
        mime: clean_mime,
        bytes,
    })
}

/// Searches HTML for an og:image, twitter:image, JSON-LD, or first <img>.
/// Priority order is normative — see TECH_REPORT §3.10.
pub fn extract_og_image(html: &str, page_url: &str) -> Option<String> {
    let search_pairs: &[(&str, &str)] = &[
        ("og:image:secure_url", "content"),
        ("og:image", "content"),
        ("twitter:image", "content"),
        ("thumbnailUrl", ""),
        ("image", ""),
    ];
    let _ = page_url;

    for (key, attr) in search_pairs {
        let mut search_pos = 0;
        while let Some(key_pos) = html[search_pos..].find(key) {
            let abs_pos = search_pos + key_pos;
            let window_start = abs_pos.saturating_sub(50);
            let window_end = (abs_pos + 512).min(html.len());
            let window = &html[window_start..window_end];

            let content_search: Vec<String> = if attr.is_empty() {
                vec![format!("\"{key}\":\"https"), format!("\"{key}\": \"https")]
            } else {
                vec!["content=\"".to_string()]
            };

            for cs in content_search {
                if let Some(cpos) = window.find(cs.as_str()) {
                    let after = &window[cpos + cs.len()..];
                    let url_start = if attr.is_empty() {
                        if after.starts_with("https") {
                            0
                        } else {
                            match after.find("https") {
                                Some(p) => p,
                                None => continue,
                            }
                        }
                    } else {
                        0
                    };
                    let url_str = &after[url_start..];
                    let end = url_str
                        .find(|c| c == '"' || c == '\'')
                        .unwrap_or(url_str.len());
                    let candidate = url_str[..end].trim();
                    if candidate.starts_with("http") && candidate.len() > 10 {
                        return Some(candidate.to_string());
                    }
                }
            }
            search_pos = abs_pos + key.len();
        }
    }

    let mut img_search_pos = 0;
    while let Some(img_pos) = html[img_search_pos..].find("<img") {
        let abs_img = img_search_pos + img_pos;
        let window_end = (abs_img + 1024).min(html.len());
        let window = &html[abs_img..window_end];
        for marker in ["src=\"https", "src='https", "src=\"//", "src='//"] {
            if let Some(spos) = window.find(marker) {
                let start_idx = spos + 5;
                let after = &window[start_idx..];
                let end = after.find(|c| c == '"' || c == '\'').unwrap_or(after.len());
                let candidate = &after[..end];
                let full_url = if candidate.starts_with("//") {
                    format!("https:{candidate}")
                } else {
                    candidate.to_string()
                };
                if full_url.starts_with("http") && full_url.len() > 10 {
                    return Some(full_url);
                }
            }
        }
        img_search_pos = abs_img + 4;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn og_image_beats_twitter_image() {
        let html = r#"<meta property="og:image" content="https://cdn.example/a.jpg"><meta name="twitter:image" content="https://cdn.example/b.jpg">"#;
        assert_eq!(
            extract_og_image(html, "https://example.com").as_deref(),
            Some("https://cdn.example/a.jpg")
        );
    }

    #[test]
    fn falls_back_to_img_src() {
        let html = r#"<html><body><img src="//cdn.example/c.png"></body></html>"#;
        assert_eq!(
            extract_og_image(html, "https://example.com").as_deref(),
            Some("https://cdn.example/c.png")
        );
    }
}
