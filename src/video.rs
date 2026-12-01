use std::{io::Read, sync::Arc, time::Duration};

use gpui::{Image, ImageFormat};
use serde::Deserialize;
use url::Url;

pub struct VideoPreview {
    pub title: String,
    pub author: String,
    pub thumbnail: Arc<Image>,
}

#[derive(Deserialize)]
struct OEmbedResponse {
    title: String,
    author_name: String,
    thumbnail_url: String,
    #[serde(default)]
    thumbnail_width: u32,
    #[serde(default)]
    thumbnail_height: u32,
}

pub fn normalize_youtube_url(input: &str) -> Result<String, String> {
    let parsed = Url::parse(input.trim())
        .map_err(|_| "Escribe una URL completa de YouTube.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("La URL debe comenzar con https://.".into());
    }

    let host = parsed.host_str().unwrap_or_default().trim_start_matches("www.");
    let video_id = if host == "youtu.be" {
        parsed
            .path_segments()
            .and_then(|mut parts| parts.next())
            .map(str::to_owned)
    } else if matches!(host, "youtube.com" | "m.youtube.com" | "music.youtube.com") {
        parsed
            .query_pairs()
            .find(|(key, _)| key == "v")
            .map(|(_, value)| value.into_owned())
            .or_else(|| {
                let mut parts = parsed.path_segments()?;
                let first = parts.next()?;
                matches!(first, "shorts" | "embed" | "live")
                    .then(|| parts.next().map(str::to_owned))
                    .flatten()
            })
    } else {
        return Err("Ese enlace no parece ser de YouTube.".into());
    }
    .ok_or_else(|| "No pude encontrar el ID del video en esa URL.".to_string())?;

    if video_id.len() != 11
        || !video_id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
    {
        return Err("El enlace no contiene un ID de video válido.".into());
    }

    Ok(format!("https://www.youtube.com/watch?v={video_id}"))
}

pub fn fetch_preview(video_url: &str) -> Result<VideoPreview, String> {
    let encoded_url: String = url::form_urlencoded::byte_serialize(video_url.as_bytes()).collect();
    let endpoint = format!("https://www.youtube.com/oembed?url={encoded_url}&format=json");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(15))
        .build();

    let metadata: OEmbedResponse = agent
        .get(&endpoint)
        .call()
        .map_err(|error| -> String {
            match error {
            ureq::Error::Status(404, _) => {
                "No encontré ese video o no está disponible para vista previa.".into()
            }
            ureq::Error::Status(_, _) => {
                "YouTube rechazó la consulta de vista previa. Inténtalo más tarde.".into()
            }
            _ => "No pude conectar con YouTube. Revisa tu conexión e inténtalo de nuevo.".into(),
            }
        })?
        .into_json()
        .map_err(|_| "YouTube respondió con metadatos que no pude leer.".to_string())?;

    if metadata.thumbnail_width > 0
        && metadata.thumbnail_height > 0
        && u64::from(metadata.thumbnail_width) * u64::from(metadata.thumbnail_height) > 20_000_000
    {
        return Err("La imagen de portada es demasiado grande.".into());
    }

    let response = agent
        .get(&metadata.thumbnail_url)
        .call()
        .map_err(|_| "Encontré el video, pero no pude descargar su portada.".to_string())?;
    let content_type = response
        .header("content-type")
        .and_then(ImageFormat::from_mime_type)
        .ok_or_else(|| "YouTube devolvió un formato de portada no compatible.".to_string())?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(5_000_001)
        .read_to_end(&mut bytes)
        .map_err(|_| "No pude leer la imagen de portada.".to_string())?;
    if bytes.len() > 5_000_000 {
        return Err("La imagen de portada supera el límite de tamaño.".into());
    }

    Ok(VideoPreview {
        title: metadata.title,
        author: metadata.author_name,
        thumbnail: Arc::new(Image::from_bytes(content_type, bytes)),
    })
}
