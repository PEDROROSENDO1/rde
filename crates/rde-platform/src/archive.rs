//! Criação e extração de arquivos compactados.
//!
//! Usa `bsdtar` (libarchive) quando disponível, que cobre tar/tar.gz/tar.bz2/
//! tar.xz/tar.zst/zip/7z para leitura e escrita e aceita nível de compressão
//! via `--options`. Se `bsdtar` não existir, cai para GNU `tar`, `unzip`,
//! `zip` e `7z`/`7zz`/`7za` instalados no sistema.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArchiveFormat {
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    Zip,
    SevenZip,
}

impl ArchiveFormat {
    pub const ALL: [Self; 7] = [
        Self::Tar,
        Self::TarGz,
        Self::TarBz2,
        Self::TarXz,
        Self::TarZst,
        Self::Zip,
        Self::SevenZip,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarBz2 => "tar.bz2",
            Self::TarXz => "tar.xz",
            Self::TarZst => "tar.zst",
            Self::Zip => "zip",
            Self::SevenZip => "7z",
        }
    }

    pub fn extension(self) -> &'static str {
        self.label()
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Tar => "Pacote sem compressão",
            Self::TarGz => "Compacto e compatível (gzip)",
            Self::TarBz2 => "Boa compressão (bzip2)",
            Self::TarXz => "Alta compressão (xz)",
            Self::TarZst => "Rápido e moderno (zstd)",
            Self::Zip => "Compatível com Windows, macOS e Linux",
            Self::SevenZip => "Alta compressão 7-Zip (LZMA2)",
        }
    }

    pub fn compressible(self) -> bool {
        !matches!(self, Self::Tar)
    }

    /// Nível mínimo aceito pelo backend para este formato.
    pub fn min_level(self) -> u8 {
        1
    }

    /// Nível máximo da interface (todos os formatos comprimidos aceitam 1–9).
    pub fn max_level(self) -> u8 {
        9
    }

    pub fn supports_level(self) -> bool {
        self.compressible()
    }
}

/// Detecta o formato pela extensão do arquivo (incluindo extensões duplas
/// como `.tar.gz`). Retorna `None` para arquivos que não são arquivos
/// suportados para extração/compactação.
pub fn detect(path: &Path) -> Option<ArchiveFormat> {
    let name = path.file_name()?.to_str()?;
    const SUFFIXES: [(&str, ArchiveFormat); 12] = [
        (".tar.gz", ArchiveFormat::TarGz),
        (".tgz", ArchiveFormat::TarGz),
        (".tar.bz2", ArchiveFormat::TarBz2),
        (".tbz2", ArchiveFormat::TarBz2),
        (".tbz", ArchiveFormat::TarBz2),
        (".tar.xz", ArchiveFormat::TarXz),
        (".txz", ArchiveFormat::TarXz),
        (".tar.zst", ArchiveFormat::TarZst),
        (".tzst", ArchiveFormat::TarZst),
        (".tar", ArchiveFormat::Tar),
        (".zip", ArchiveFormat::Zip),
        (".7z", ArchiveFormat::SevenZip),
    ];
    for (suffix, format) in SUFFIXES {
        if ends_with_ignore_ascii_case(name, suffix) {
            return Some(format);
        }
    }
    None
}

fn ends_with_ignore_ascii_case(text: &str, suffix: &str) -> bool {
    let text = text.as_bytes();
    let suffix = suffix.as_bytes();
    text.len() >= suffix.len() && text[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

/// Nome base (sem extensão de arquivo) para gerar a pasta de extração ou o
/// nome sugerido de um novo arquivo.
pub fn archive_stem(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    const SUFFIXES: [&str; 12] = [
        ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tbz", ".tar.xz", ".txz", ".tar.zst", ".tzst",
        ".tar", ".zip", ".7z",
    ];
    for suffix in SUFFIXES {
        if ends_with_ignore_ascii_case(name, suffix) && name.len() >= suffix.len() {
            let stem = &name[..name.len() - suffix.len()];
            if !stem.is_empty() {
                return Some(stem.to_string());
            }
        }
    }
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .map(str::to_string)
}

/// Escolhe uma pasta nova para extrair `archive` dentro de `parent`, sem
/// sobrescrever pastas existentes.
pub fn unique_extract_dir(parent: &Path, archive: &Path) -> PathBuf {
    let base = archive_stem(archive).unwrap_or_else(|| "extraido".to_string());
    let first = parent.join(&base);
    if !first.exists() {
        return first;
    }
    for n in 2.. {
        let candidate = parent.join(format!("{base} ({n})"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

fn find_program(names: &[&str]) -> Option<PathBuf> {
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in names {
                let candidate = dir.join(name);
                if seen.insert(candidate.clone()) {
                    candidates.push(candidate);
                }
            }
        }
    }
    for dir in [
        "/usr/local/sbin",
        "/usr/local/bin",
        "/usr/sbin",
        "/usr/bin",
        "/sbin",
        "/bin",
    ] {
        for name in names {
            let candidate = PathBuf::from(dir).join(name);
            if seen.insert(candidate.clone()) {
                candidates.push(candidate);
            }
        }
    }
    candidates.into_iter().find(|candidate| candidate.is_file())
}

fn last_error_line(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("operação falhou")
        .to_string()
}

fn run_command(command: &mut Command, context: &str) -> Result<(), String> {
    command
        .env("LC_ALL", "C")
        .env("LANG", "C")
        // Ferramentas como `zip`/`7z` listam cada arquivo no stdout; descartar
        // evita bufferizar toda a saída em memória em arquivos grandes.
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let output = command
        .output()
        .map_err(|err| format!("{context}: não foi possível executar a ferramenta: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("{context}: {}", last_error_line(&output)))
    }
}

fn bsdtar() -> Option<PathBuf> {
    find_program(&["bsdtar"])
}

/// Extrai `archive` para dentro de `dest_dir`. Em caso de falha remove a pasta
/// criada para não deixar extração parcial visível.
pub fn extract_archive(archive: &Path, dest_dir: &Path) -> Result<(), String> {
    let format = detect(archive).ok_or_else(|| {
        format!(
            "Formato de arquivo não suportado para extração: {}",
            archive.display()
        )
    })?;
    let meta = fs::metadata(archive)
        .map_err(|err| format!("Não foi possível acessar {}: {err}", archive.display()))?;
    if !meta.is_file() {
        return Err("O item selecionado não é um arquivo.".to_string());
    }

    let created_dest = !dest_dir.exists();
    fs::create_dir_all(dest_dir).map_err(|err| {
        format!(
            "Não foi possível criar a pasta de extração {}: {err}",
            dest_dir.display()
        )
    })?;

    let result = extract_into(archive, dest_dir, format);
    if result.is_err() && created_dest {
        let _ = fs::remove_dir_all(dest_dir);
    }
    result
}

fn extract_into(archive: &Path, dest_dir: &Path, format: ArchiveFormat) -> Result<(), String> {
    if let Some(bsdtar) = bsdtar() {
        let mut command = Command::new(&bsdtar);
        command
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(dest_dir)
            .arg("--no-same-owner")
            .arg("--no-same-permissions");
        return run_command(
            &mut command,
            &format!("Não foi possível extrair “{}”", display_name(archive)),
        );
    }

    match format {
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst => {
            let tar = find_program(&["tar"]).ok_or_else(|| {
                "Nenhuma ferramenta de extração encontrada (instale tar ou bsdtar).".to_string()
            })?;
            let mut command = Command::new(tar);
            match format {
                ArchiveFormat::TarGz => {
                    command.arg("-xzf");
                }
                ArchiveFormat::TarBz2 => {
                    command.arg("-xjf");
                }
                ArchiveFormat::TarXz => {
                    command.arg("-xJf");
                }
                ArchiveFormat::TarZst => {
                    command.arg("--zstd").arg("-xf");
                }
                _ => {
                    command.arg("-xf");
                }
            }
            command
                .arg(archive)
                .arg("-C")
                .arg(dest_dir)
                .arg("--no-same-owner")
                .arg("--no-same-permissions");
            run_command(
                &mut command,
                &format!("Não foi possível extrair “{}”", display_name(archive)),
            )
        }
        ArchiveFormat::Zip => {
            let unzip = find_program(&["unzip"]).ok_or_else(|| {
                "Nenhuma ferramenta para ZIP encontrada (instale unzip ou bsdtar).".to_string()
            })?;
            let mut command = Command::new(unzip);
            command
                .arg("-q")
                .arg("-o")
                .arg(archive)
                .arg("-d")
                .arg(dest_dir);
            run_command(
                &mut command,
                &format!("Não foi possível extrair “{}”", display_name(archive)),
            )
        }
        ArchiveFormat::SevenZip => {
            let seven = find_program(&["7z", "7zz", "7za"]).ok_or_else(|| {
                "Nenhuma ferramenta para 7-Zip encontrada (instale 7zip/p7zip ou bsdtar)."
                    .to_string()
            })?;
            let mut output_arg = OsString::from("-o");
            output_arg.push(dest_dir.as_os_str());
            let mut command = Command::new(seven);
            command.arg("x").arg("-y").arg(output_arg).arg(archive);
            run_command(
                &mut command,
                &format!("Não foi possível extrair “{}”", display_name(archive)),
            )
        }
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn bsdtar_options(format: ArchiveFormat, level: u8) -> Option<String> {
    let level = level.clamp(format.min_level(), format.max_level());
    match format {
        ArchiveFormat::Tar => None,
        ArchiveFormat::TarGz => Some(format!("gzip:compression-level={level}")),
        ArchiveFormat::TarBz2 => Some(format!("bzip2:compression-level={level}")),
        ArchiveFormat::TarXz => Some(format!("xz:compression-level={level}")),
        ArchiveFormat::TarZst => Some(format!("zstd:compression-level={level}")),
        ArchiveFormat::Zip => Some(format!(
            "zip:compression=deflate,zip:compression-level={level}"
        )),
        ArchiveFormat::SevenZip => Some(format!(
            "7zip:compression=lzma2,7zip:compression-level={level}"
        )),
    }
}

/// Compacta os itens de `paths` (todos na mesma pasta) em `dest`, no formato
/// indicado e com nível de compressão de 1 a 9.
pub fn compress_archive(
    paths: &[PathBuf],
    dest: &Path,
    format: ArchiveFormat,
    level: u8,
) -> Result<(), String> {
    if paths.is_empty() {
        return Err("Selecione pelo menos um item para compactar.".to_string());
    }
    if dest.exists() {
        return Err(format!(
            "Já existe um arquivo chamado “{}”.",
            display_name(dest)
        ));
    }
    let parent = paths[0]
        .parent()
        .ok_or_else(|| "Não foi possível localizar a pasta dos itens.".to_string())?;
    if paths.iter().any(|path| path.parent() != Some(parent)) {
        return Err("Os itens selecionados precisam estar na mesma pasta.".to_string());
    }
    let names: Vec<OsString> = paths
        .iter()
        .map(|path| {
            path.file_name()
                .map(|name| name.to_os_string())
                .ok_or_else(|| format!("Caminho inválido: {}", path.display()))
        })
        .collect::<Result<_, _>>()?;
    for path in paths {
        if !path.exists() {
            return Err(format!("“{}” não existe mais.", display_name(path)));
        }
    }
    let _ = fs::create_dir_all(dest.parent().unwrap_or(parent));
    let result = compress_with_tools(parent, dest, &names, format, level);
    if result.is_err() && dest.exists() {
        let _ = fs::remove_file(dest);
    }
    result
}

fn compress_with_tools(
    parent: &Path,
    dest: &Path,
    names: &[OsString],
    format: ArchiveFormat,
    level: u8,
) -> Result<(), String> {
    let context = format!("Não foi possível compactar em {}", format.label());
    if let Some(bsdtar) = bsdtar() {
        let mut command = Command::new(bsdtar);
        if let Some(options) = bsdtar_options(format, level) {
            command.arg("--options").arg(options);
        }
        command
            .arg("-a")
            .arg("-cf")
            .arg(dest)
            .arg("--")
            .args(names)
            .current_dir(parent);
        return run_command(&mut command, &context);
    }

    match format {
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst => {
            let tar = find_program(&["tar"]).ok_or_else(|| {
                "Nenhuma ferramenta para TAR encontrada (instale tar ou bsdtar).".to_string()
            })?;
            let compressor = match format {
                ArchiveFormat::Tar => None,
                ArchiveFormat::TarGz => Some(("gzip", "gzip")),
                ArchiveFormat::TarBz2 => Some(("bzip2", "bzip2")),
                ArchiveFormat::TarXz => Some(("xz", "xz")),
                ArchiveFormat::TarZst => Some(("zstd", "zstd")),
                _ => unreachable!(),
            };
            let mut command = Command::new(tar);
            if let Some((program, label)) = compressor {
                if find_program(&[program]).is_none() {
                    return Err(format!(
                        "O compactador “{label}” não está instalado (instale {label} ou bsdtar)."
                    ));
                }
                command.arg("-I").arg(format!("{program} -{level}"));
            }
            command
                .arg("-cf")
                .arg(dest)
                .arg("--")
                .args(names)
                .current_dir(parent);
            run_command(&mut command, &context)
        }
        ArchiveFormat::Zip => {
            let zip = find_program(&["zip"]).ok_or_else(|| {
                "Nenhuma ferramenta para ZIP encontrada (instale zip ou bsdtar).".to_string()
            })?;
            let mut command = Command::new(zip);
            command
                .arg("-r")
                .arg(format!("-{level}"))
                .arg(dest)
                .arg("--")
                .args(names)
                .current_dir(parent);
            run_command(&mut command, &context)
        }
        ArchiveFormat::SevenZip => {
            let seven = find_program(&["7z", "7zz", "7za"]).ok_or_else(|| {
                "Nenhuma ferramenta para 7-Zip encontrada (instale 7zip/p7zip ou bsdtar)."
                    .to_string()
            })?;
            let mut command = Command::new(seven);
            command
                .arg("a")
                .arg("-y")
                .arg(format!("-mx={level}"))
                .arg(dest)
                .arg("--")
                .args(names)
                .current_dir(parent);
            run_command(&mut command, &context)
        }
    }
}

/// Nome de arquivo seguro para o campo de nome do diálogo de compactação.
pub fn validate_archive_name(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        Err("Informe um nome para o arquivo compactado.".to_string())
    } else if name == "." || name == ".." {
        Err("Esse nome é reservado.".to_string())
    } else if name.contains('/') || name.contains('\0') {
        Err("O nome não pode conter “/”.".to_string())
    } else if name.chars().any(char::is_control) {
        Err("O nome contém caracteres inválidos.".to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_archive_formats() {
        assert_eq!(detect(Path::new("a.tar")), Some(ArchiveFormat::Tar));
        assert_eq!(detect(Path::new("a.tar.gz")), Some(ArchiveFormat::TarGz));
        assert_eq!(detect(Path::new("a.TGZ")), Some(ArchiveFormat::TarGz));
        assert_eq!(detect(Path::new("a.tar.bz2")), Some(ArchiveFormat::TarBz2));
        assert_eq!(detect(Path::new("a.tbz2")), Some(ArchiveFormat::TarBz2));
        assert_eq!(detect(Path::new("a.tar.xz")), Some(ArchiveFormat::TarXz));
        assert_eq!(detect(Path::new("a.txz")), Some(ArchiveFormat::TarXz));
        assert_eq!(detect(Path::new("a.tar.zst")), Some(ArchiveFormat::TarZst));
        assert_eq!(detect(Path::new("a.tzst")), Some(ArchiveFormat::TarZst));
        assert_eq!(detect(Path::new("a.zip")), Some(ArchiveFormat::Zip));
        assert_eq!(detect(Path::new("a.7z")), Some(ArchiveFormat::SevenZip));
        assert_eq!(detect(Path::new("a.rar")), None);
        assert_eq!(detect(Path::new("a.txt")), None);
        assert_eq!(detect(Path::new("a.AppImage")), None);
    }

    #[test]
    fn stems_and_unique_dirs() {
        assert_eq!(
            archive_stem(Path::new("/tmp/foo.tar.gz")).as_deref(),
            Some("foo")
        );
        assert_eq!(
            archive_stem(Path::new("/tmp/foo.7z")).as_deref(),
            Some("foo")
        );
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("foo")).unwrap();
        assert_eq!(
            unique_extract_dir(dir.path(), Path::new("/tmp/foo.tar.gz")),
            dir.path().join("foo (2)")
        );
    }

    #[test]
    fn validates_archive_names() {
        assert!(validate_archive_name("backup").is_ok());
        assert!(validate_archive_name("  ").is_err());
        assert!(validate_archive_name("a/b").is_err());
        assert!(validate_archive_name("..").is_err());
    }

    #[test]
    fn round_trips_supported_formats_when_bsdtar_is_available() {
        if bsdtar().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("a.txt"), "conteudo de teste\n".repeat(200)).unwrap();
        fs::write(src.join("b.txt"), "outro arquivo\n").unwrap();

        for (index, format) in ArchiveFormat::ALL.into_iter().enumerate() {
            let dest = dir
                .path()
                .join(format!("saida-{index}.{}", format.extension()));
            let level = if index % 2 == 0 { 1 } else { 9 };
            compress_archive(std::slice::from_ref(&src), &dest, format, level).unwrap();
            assert!(dest.is_file(), "arquivo {} não criado", dest.display());

            let out = dir.path().join(format!("extraido-{index}"));
            extract_archive(&dest, &out).unwrap();
            assert_eq!(
                fs::read_to_string(out.join("src").join("a.txt")).unwrap(),
                "conteudo de teste\n".repeat(200)
            );
            assert_eq!(
                fs::read_to_string(out.join("src").join("b.txt")).unwrap(),
                "outro arquivo\n"
            );
        }
    }
}
