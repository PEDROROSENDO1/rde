//! Avatares (ícones de perfil) dos usuários do sistema.
//!
//! O `rde-greeter` roda como o usuário `greeter`, sem acesso às pastas pessoais
//! dos usuários. Por isso os avatares ficam em um diretório público do sistema:
//!
//! - `/etc/rde/avatars/<usuario>.png` (diretório `755`, arquivo `644`).
//!
//! O `rde-settings` prepara a imagem (recorte quadrado centralizado e
//! redimensionamento para 256×256 PNG) e grava no diretório do sistema via
//! `pkexec` quando não está rodando como root. O greeter só precisa ler o PNG.

use crate::cmd;
use image::imageops::FilterType;
use std::fs;
use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Diretório padrão dos avatares do sistema, legível por qualquer usuário.
pub const SYSTEM_AVATAR_DIR: &str = "/etc/rde/avatars";
/// Variável de ambiente opcional para redirecionar o diretório (testes e
/// empacotamentos isolados).
pub const AVATAR_DIR_ENV: &str = "RDE_AVATAR_DIR";
/// Lado da imagem normalizada gravada em disco.
pub const AVATAR_SIZE: u32 = 256;
const MAX_SOURCE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_SOURCE_DIMENSION: u32 = 8192;
const ACTION_TIMEOUT: Duration = Duration::from_secs(45);

/// Diretório efetivo dos avatares (respeita `RDE_AVATAR_DIR`).
pub fn avatar_dir() -> PathBuf {
    std::env::var_os(AVATAR_DIR_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(SYSTEM_AVATAR_DIR))
}

/// Valida o nome de usuário antes de usá-lo como nome de arquivo.
pub fn is_safe_username(username: &str) -> bool {
    !username.is_empty()
        && username.len() <= 64
        && !username.starts_with('.')
        && username
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '$'))
}

/// Caminho do avatar dentro de um diretório qualquer (`None` se o nome for
/// inválido para evitar travessia de caminho).
pub fn avatar_path_in(dir: &Path, username: &str) -> Option<PathBuf> {
    is_safe_username(username).then(|| dir.join(format!("{username}.png")))
}

/// Caminho canônico do avatar no diretório efetivo.
pub fn avatar_path_for(username: &str) -> Option<PathBuf> {
    avatar_path_in(&avatar_dir(), username)
}

/// Devolve o caminho do avatar apenas se o arquivo existir.
pub fn avatar_for_user(username: &str) -> Option<PathBuf> {
    avatar_path_for(username).filter(|path| path.is_file())
}

/// Lê, recorta em quadrado centralizado e redimensiona a imagem para PNG
/// 256×256. Formatos aceitos: os habilitados no crate `image` (PNG, JPEG,
/// WebP, GIF estático/primeiro quadro e BMP).
pub fn render_avatar_png(source: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(source)
        .map_err(|err| format!("não foi possível ler {}: {err}", source.display()))?;
    if !meta.is_file() {
        return Err(format!("{} não é um arquivo", source.display()));
    }
    if meta.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "a imagem é grande demais (máximo {} MB)",
            MAX_SOURCE_BYTES / (1024 * 1024)
        ));
    }

    let (width, height) = image::image_dimensions(source)
        .map_err(|err| format!("imagem inválida ou formato não suportado: {err}"))?;
    if width == 0 || height == 0 || width > MAX_SOURCE_DIMENSION || height > MAX_SOURCE_DIMENSION {
        return Err(format!(
            "dimensões inválidas ({width}×{height}); use no máximo {MAX_SOURCE_DIMENSION}×{MAX_SOURCE_DIMENSION}"
        ));
    }

    let image =
        image::open(source).map_err(|err| format!("não foi possível abrir a imagem: {err}"))?;
    let side = image.width().min(image.height());
    let x = (image.width() - side) / 2;
    let y = (image.height() - side) / 2;
    let cropped = image.crop_imm(x, y, side, side);
    let resized = cropped.resize_exact(AVATAR_SIZE, AVATAR_SIZE, FilterType::Lanczos3);

    let mut output = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut output), image::ImageFormat::Png)
        .map_err(|err| format!("falha ao codificar o avatar em PNG: {err}"))?;
    Ok(output)
}

fn is_root() -> bool {
    // SAFETY: `geteuid` não recebe ponteiros e é sempre seguro.
    unsafe { libc::geteuid() == 0 }
}

fn quote_path(path: &Path) -> Result<String, String> {
    let text = path.to_string_lossy();
    shlex::try_quote(&text)
        .map(|quoted| quoted.into_owned())
        .map_err(|err| format!("caminho inválido: {err}"))
}

fn run_admin_script(script: &str) -> Result<(), String> {
    if is_root() {
        cmd::run_ok("sh", &["-c", script], None, ACTION_TIMEOUT).map(|_| ())
    } else {
        if !cmd::has_tool("pkexec") {
            return Err("pkexec não está instalado (instale polkit)".to_string());
        }
        // Mesmo padrão de `sync_greeter_system`: um único script executa a
        // operação administrativa e o Polkit pede autorização uma vez.
        let output = Command::new("pkexec")
            .args(["sh", "-c", script])
            .output()
            .map_err(|err| format!("falha ao executar pkexec: {err}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                "autorização cancelada ou falhou ao gravar o avatar no sistema.".to_string()
            } else {
                stderr
            })
        }
    }
}

fn write_avatar_as_root(dest: &Path, png: &[u8]) -> Result<(), String> {
    let dir = dest
        .parent()
        .ok_or_else(|| "caminho de avatar inválido".to_string())?;
    fs::create_dir_all(dir).map_err(|err| format!("falha ao criar {}: {err}", dir.display()))?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o755))
        .map_err(|err| format!("falha ao ajustar permissões de {}: {err}", dir.display()))?;

    let file_name = dest
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "caminho de avatar inválido".to_string())?;
    let tmp = dir.join(format!(".{file_name}.{}.tmp", std::process::id()));
    fs::write(&tmp, png).map_err(|err| format!("falha ao gravar avatar: {err}"))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644))
        .map_err(|err| format!("falha ao ajustar permissões do avatar: {err}"))?;
    if let Err(err) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("falha ao salvar avatar: {err}"));
    }
    Ok(())
}

/// Instala (ou substitui) o avatar do usuário `username` a partir de `source`.
/// Devolve o caminho público gerado em `/etc/rde/avatars/<username>.png`.
pub fn set_user_avatar(username: &str, source: &Path) -> Result<PathBuf, String> {
    let dest = avatar_path_for(username)
        .ok_or_else(|| "nome de usuário inválido para ícone de perfil".to_string())?;
    let png = render_avatar_png(source)?;

    if is_root() {
        write_avatar_as_root(&dest, &png)?;
        return Ok(dest);
    }

    let mut temp = tempfile::NamedTempFile::new()
        .map_err(|err| format!("falha ao criar arquivo temporário: {err}"))?;
    temp.write_all(&png)
        .map_err(|err| format!("falha ao preparar o avatar: {err}"))?;
    temp.as_file()
        .sync_all()
        .map_err(|err| format!("falha ao sincronizar o avatar: {err}"))?;

    let dir = dest
        .parent()
        .ok_or_else(|| "caminho de avatar inválido".to_string())?;
    let file_name = dest
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "caminho de avatar inválido".to_string())?;
    let tmp_dest = dir.join(format!(".{file_name}.{}.tmp", std::process::id()));
    let q_dir = quote_path(dir)?;
    let q_tmp = quote_path(temp.path())?;
    let q_tmp_dest = quote_path(&tmp_dest)?;
    let q_dest = quote_path(&dest)?;
    let script = format!(
        "set -e\ninstall -d -m 755 {q_dir}\nchmod 755 {q_dir}\ninstall -m 644 {q_tmp} {q_tmp_dest}\nmv -f {q_tmp_dest} {q_dest}\n"
    );
    run_admin_script(&script)?;
    Ok(dest)
}

/// Remove o avatar personalizado do usuário (volta à inicial do nome).
pub fn clear_user_avatar(username: &str) -> Result<(), String> {
    let dest = avatar_path_for(username)
        .ok_or_else(|| "nome de usuário inválido para ícone de perfil".to_string())?;
    if !dest.exists() {
        return Ok(());
    }
    if is_root() {
        return match fs::remove_file(&dest) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("falha ao remover avatar: {err}")),
        };
    }
    let q_dest = quote_path(&dest)?;
    let script = format!("rm -f -- {q_dest}\n");
    run_admin_script(&script)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn write_test_png(path: &Path, width: u32, height: u32) {
        let mut image = RgbaImage::new(width, height);
        for (x, _y, pixel) in image.enumerate_pixels_mut() {
            *pixel = if x < width / 2 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            };
        }
        image.save(path).unwrap();
    }

    #[test]
    fn validates_usernames_for_avatar_files() {
        assert!(is_safe_username("pingo"));
        assert!(is_safe_username("maria.silva"));
        assert!(is_safe_username("user-1"));
        assert!(!is_safe_username(""));
        assert!(!is_safe_username("../root"));
        assert!(!is_safe_username("a/b"));
        assert!(!is_safe_username(".hidden"));
        let dir = Path::new("/tmp/avatars");
        assert_eq!(
            avatar_path_in(dir, "pingo"),
            Some(PathBuf::from("/tmp/avatars/pingo.png"))
        );
        assert_eq!(avatar_path_in(dir, "../evil"), None);
    }

    #[test]
    fn renders_center_cropped_square_png() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("wide.png");
        write_test_png(&source, 400, 100);

        let png = render_avatar_png(&source).expect("avatar válido");
        let decoded = image::load_from_memory(&png)
            .expect("png válido")
            .to_rgba8();
        assert_eq!(decoded.width(), AVATAR_SIZE);
        assert_eq!(decoded.height(), AVATAR_SIZE);
        // O recorte central de uma imagem 400×100 (faixa x=150..250) tem
        // pixels vermelhos à esquerda e azuis à direita.
        let left = decoded.get_pixel(16, AVATAR_SIZE / 2);
        let right = decoded.get_pixel(AVATAR_SIZE - 16, AVATAR_SIZE / 2);
        assert!(left[0] > left[2], "esquerda deveria ser vermelha: {left:?}");
        assert!(right[2] > right[0], "direita deveria ser azul: {right:?}");
    }

    #[test]
    fn rejects_missing_or_non_image_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nao-existe.png");
        assert!(render_avatar_png(&missing).is_err());

        let text = dir.path().join("texto.png");
        fs::write(&text, b"nao sou uma imagem").unwrap();
        assert!(render_avatar_png(&text).is_err());
    }
}
