//! Iconos por mascota (ventana y bandeja), embebidos en el binario.

use tauri::image::Image;

static LUNA: &[u8] = include_bytes!("../../icons/luna.png");
static DINO: &[u8] = include_bytes!("../../icons/dino.png");
static PANTER: &[u8] = include_bytes!("../../icons/panter.ico");
static ATLAS: &[u8] = include_bytes!("../../icons/atlas.png");

pub fn mascot_icon(mascot: &str) -> Option<Image<'static>> {
    let bytes = match mascot {
        "luna" => LUNA,
        "panter" => PANTER,
        "atlas" | "nova" => ATLAS,
        _ => DINO,
    };
    match Image::from_bytes(bytes) {
        Ok(img) => Some(img),
        Err(e) => {
            tracing::warn!("icono de {mascot}: {e}");
            None
        }
    }
}
