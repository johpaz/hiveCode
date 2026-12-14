use base64::Engine as _;

pub fn osc52_sequence(text: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    format!("\x1b]52;c;{encoded}\x07")
}

/// Copia al portapapeles del sistema (arboard) y además emite OSC52 para terminales remotas.
/// El `Clipboard` se conserva vivo: en Linux el contenido desaparece si su dueño se destruye.
#[cfg(not(test))]
pub fn copy_text(text: &str) -> std::io::Result<()> {
    use std::io::{Write, stdout};
    use std::sync::{Mutex, OnceLock};

    static HOLDER: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();
    let native_ok = {
        let mut guard = HOLDER
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = arboard::Clipboard::new().ok();
        }
        guard
            .as_mut()
            .is_some_and(|cb| cb.set_text(text.to_string()).is_ok())
    };

    // Wayland sin data-control: wl-copy se queda como dueño de la selección por su cuenta.
    let native_ok = native_ok || {
        use std::process::{Command, Stdio};
        Command::new("wl-copy")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .and_then(|mut child| {
                child
                    .stdin
                    .take()
                    .map(|mut i| i.write_all(text.as_bytes()))
                    .transpose()?;
                Ok(())
            })
            .is_ok()
    };

    let mut out = stdout();
    let osc = out
        .write_all(osc52_sequence(text).as_bytes())
        .and_then(|_| out.flush());
    if native_ok { Ok(()) } else { osc }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc52_encodes_text_without_writing_to_stderr() {
        assert_eq!(osc52_sequence("hola"), "\x1b]52;c;aG9sYQ==\x07");
    }
}

/// Where pasted images are kept so `hivecode` can read them when the message is sent.
fn pasted_dir() -> std::path::PathBuf {
    let home = std::env::var_os("HIVECODE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".hivecode")))
        .unwrap_or_else(std::env::temp_dir);
    home.join("pasted")
}

/// Encodes an RGBA image as PNG.
pub fn encode_png(width: usize, height: usize, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || rgba.len() != width * height * 4 {
        return Err("la imagen del portapapeles no es válida".into());
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Saves the image on the clipboard (if there is one) and returns the text to put in the message:
/// `[img:/ruta/al.png]`.
pub fn paste_image() -> Result<String, String> {
    let image = arboard::Clipboard::new()
        .and_then(|mut cb| cb.get_image())
        .map_err(|e| e.to_string())?;
    let png = encode_png(image.width, image.height, &image.bytes)?;
    let dir = pasted_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = dir.join(format!("imagen-{stamp}.png"));
    std::fs::write(&path, png).map_err(|e| e.to_string())?;
    Ok(format!("[img:{}]", path.display()))
}

/// A dragged-in file arrives as pasted text holding its path; if it is an image, the text for the
/// message (`[img:/ruta]`), otherwise `None`.
pub fn image_path_token(pasted: &str) -> Option<String> {
    let text = pasted.trim().trim_matches(|c| c == '\'' || c == '"');
    let text = text
        .strip_prefix("file://")
        .unwrap_or(text)
        .replace("\\ ", " ");
    let lower = text.to_lowercase();
    let is_image = [".png", ".jpg", ".jpeg", ".gif", ".webp"]
        .iter()
        .any(|ext| lower.ends_with(ext));
    (is_image && std::path::Path::new(&text).is_file()).then(|| format!("[img:{text}]"))
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn rgba_pixels_become_a_png() {
        let png = encode_png(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
        assert!(encode_png(2, 2, &[0; 4]).is_err(), "wrong size is refused");
    }

    #[test]
    fn a_dragged_image_path_becomes_a_token_and_other_text_does_not() {
        let dir = std::env::temp_dir().join(format!("hivetui-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mi captura.png");
        std::fs::write(&file, b"x").unwrap();
        let token = image_path_token(&format!("'{}'", file.display())).unwrap();
        assert_eq!(token, format!("[img:{}]", file.display()));
        assert_eq!(image_path_token("hola mundo"), None);
        assert_eq!(image_path_token("/no/existe.png"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
