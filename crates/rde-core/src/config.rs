//! Configuração persistente do RDE.
//!
//! Layout: `~/.config/rocket/<app>/config.ron` (ex.: `rocket/rde/config.ron`).
//! O tema do shell fica em `~/.config/rocket/rde/theme.ron`.
//!
//! A escrita é atômica (arquivo temporário + `rename`), evitando que um crash
//! no meio da gravação deixe o shell sem configuração.

use crate::theme::{ThemeTokens, clamp_finite};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Versão do schema de `config.ron`. Arquivos antigos (sem o campo) são lidos
/// com `None` e migrados por [`RdeConfig::normalize`].
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Escuro",
            Self::Light => "Claro",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RdeConfig {
    /// Versão do schema; `None` em arquivos anteriores ao versionamento.
    pub schema_version: Option<u32>,
    pub theme_mode: ThemeMode,
    pub dock: DockConfig,
    pub top_bar: TopBarConfig,
    /// Papel de parede do desktop (imagem, imagem animada ou vídeo).
    pub wallpaper: WallpaperConfig,
    /// IDs de aplicativos fixados na dock, na ordem exibida.
    pub pinned_apps: Vec<String>,
}

/// Como o papel de parede se ajusta à resolução de cada monitor.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum WallpaperFit {
    /// Preenche a tela, cortando o excesso sem distorcer.
    #[default]
    Fill,
    /// Mostra a imagem inteira, com bordas se necessário.
    Fit,
    /// Estica para preencher a tela (pode distorcer).
    Stretch,
    /// Centraliza na resolução original, sem ampliar além dela.
    Center,
}

impl WallpaperFit {
    pub const ALL: [Self; 4] = [Self::Fill, Self::Fit, Self::Stretch, Self::Center];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Fit => "fit",
            Self::Stretch => "stretch",
            Self::Center => "center",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fill => "Preencher (recortar)",
            Self::Fit => "Ajustar (bordas)",
            Self::Stretch => "Esticar",
            Self::Center => "Centralizar",
        }
    }
}

/// Configuração do papel de parede.
///
/// `source` aponta para a **cópia do arquivo original** guardada em
/// `~/.local/share/rocket/rde/wallpapers/originals/`. As versões redimensionadas
/// para cada resolução ficam em cache (`~/.cache/rocket/rde/wallpapers`), então
/// trocar de monitor ou de resolução nunca perde qualidade nem depende do
/// arquivo original do usuário continuar no mesmo lugar.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct WallpaperConfig {
    pub source: Option<String>,
    pub fit: WallpaperFit,
    /// Nome original do arquivo, apenas informativo para a interface.
    pub original_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DockConfig {
    pub icon_size: f32,
    pub magnify: bool,
    pub show_running_indicators: bool,
    /// Margem entre o fim da tela e a dock.
    pub margin: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TopBarConfig {
    pub height: f32,
    pub show_clock: bool,
    pub show_seconds: bool,
    pub show_battery: bool,
    pub show_volume: bool,
    pub show_network: bool,
}

impl Default for RdeConfig {
    fn default() -> Self {
        Self {
            // `None` no padrão: `normalize()` grava a versão atual. Assim um
            // arquivo antigo (sem o campo) também chega como `None` e pode ser
            // migrado explicitamente antes de ser salvo de novo.
            schema_version: None,
            theme_mode: ThemeMode::Dark,
            dock: DockConfig::default(),
            top_bar: TopBarConfig::default(),
            wallpaper: WallpaperConfig::default(),
            pinned_apps: vec![
                "rde-files".to_string(),
                "rde-settings".to_string(),
                "org.gnome.Terminal".to_string(),
            ],
        }
    }
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            icon_size: 46.0,
            magnify: true,
            show_running_indicators: true,
            margin: 10.0,
        }
    }
}

impl Default for TopBarConfig {
    fn default() -> Self {
        Self {
            height: 32.0,
            show_clock: true,
            show_seconds: false,
            show_battery: true,
            show_volume: true,
            show_network: true,
        }
    }
}

impl DockConfig {
    /// Limita valores carregados de disco a faixas seguras.
    fn normalize(&mut self) {
        self.icon_size = clamp_finite(self.icon_size, 36.0, 54.0, 46.0);
        self.margin = clamp_finite(self.margin, 0.0, 64.0, 10.0);
    }
}

impl TopBarConfig {
    /// Limita valores carregados de disco a faixas seguras.
    fn normalize(&mut self) {
        self.height = clamp_finite(self.height, 24.0, 64.0, 32.0);
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("não foi possível localizar o diretório de configuração")]
    NoConfigDir,
    #[error("erro de I/O em {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("erro de I/O: {0}")]
    IoRaw(#[from] io::Error),
    #[error("erro ao interpretar {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    #[error("erro ao serializar a configuração: {0}")]
    Serialize(#[from] ron::Error),
}

/// Namespace dos aplicativos do RDE em `~/.config/rocket`.
pub const APP_NAMESPACE: &str = "rocket";

/// Diretório de configuração de um app do RDE:
/// `~/.config/rocket/<app>`.
pub fn config_dir_for(app: &str) -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_NAMESPACE).join(app))
}

/// Caminho de um arquivo de configuração de um app do RDE.
pub fn app_config_path(app: &str, file: &str) -> Option<PathBuf> {
    config_dir_for(app).map(|dir| dir.join(file))
}

/// Diretório de configuração do shell (`~/.config/rocket/rde`).
pub fn config_dir() -> Option<PathBuf> {
    config_dir_for("rde")
}

pub fn config_path() -> Option<PathBuf> {
    app_config_path("rde", "config.ron")
}

pub fn theme_path() -> Option<PathBuf> {
    app_config_path("rde", "theme.ron")
}

/// Caminho da configuração do greeter para o usuário atual (`~/.config/rocket/rde/greeter.ron`).
pub fn greeter_config_path() -> Option<PathBuf> {
    app_config_path("rde", "greeter.ron")
}

/// Caminho da configuração global do greeter lida quando o `greetd` executa como usuário `greeter`.
pub const SYSTEM_GREETER_CONFIG_PATH: &str = "/etc/rde/greeter.ron";

/// Configuração da tela de login (`rde-greeter`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GreeterConfig {
    /// Caminho opcional para uma imagem de fundo personalizada.
    pub background_image: Option<String>,
    /// Escurecimento (overlay) sobre o fundo para manter a leitura (0.0 a 0.85).
    pub background_dim: f32,
    /// Exibe relógio e data na tela de login.
    pub show_clock: bool,
    /// Modo de tema usado na tela de login.
    pub theme_mode: ThemeMode,
    /// Arredondamento (em px) dos campos de senha e cartões.
    pub input_radius: f32,
}

impl Default for GreeterConfig {
    fn default() -> Self {
        Self {
            background_image: None,
            background_dim: 0.35,
            show_clock: true,
            theme_mode: ThemeMode::Dark,
            input_radius: 16.0,
        }
    }
}

impl GreeterConfig {
    /// Normaliza valores carregados do disco para faixas seguras.
    pub fn normalize(&mut self) {
        self.background_dim = clamp_finite(self.background_dim, 0.0, 0.85, 0.35);
        self.input_radius = clamp_finite(self.input_radius, 6.0, 28.0, 16.0);
        self.background_image = self
            .background_image
            .take()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());
    }

    /// Carrega a configuração do ponto de vista do `rde-greeter`.
    ///
    /// Prioridade: `RDE_GREETER_CONFIG` -> `/etc/rde/greeter.ron` ->
    /// `~/.config/rocket/rde/greeter.ron` -> padrão.
    pub fn load_for_greeter() -> Self {
        if let Some(env_path) = std::env::var_os("RDE_GREETER_CONFIG")
            && !env_path.is_empty()
        {
            let path = PathBuf::from(env_path);
            if path.is_file()
                && let Ok(cfg) = Self::load_from(&path)
            {
                return cfg;
            }
        }

        let system_path = Path::new(SYSTEM_GREETER_CONFIG_PATH);
        if system_path.is_file()
            && let Ok(cfg) = Self::load_from(system_path)
        {
            return cfg;
        }

        if let Some(user_path) = greeter_config_path()
            && user_path.is_file()
            && let Ok(cfg) = Self::load_from(&user_path)
        {
            return cfg;
        }

        let mut cfg = Self::default();
        cfg.normalize();
        cfg
    }

    /// Carrega a configuração para edição no `rde-settings`.
    pub fn load_user() -> Self {
        if let Some(user_path) = greeter_config_path()
            && user_path.is_file()
            && let Ok(cfg) = Self::load_from(&user_path)
        {
            return cfg;
        }

        let system_path = Path::new(SYSTEM_GREETER_CONFIG_PATH);
        if system_path.is_file()
            && let Ok(cfg) = Self::load_from(system_path)
        {
            return cfg;
        }

        let mut cfg = Self::default();
        cfg.normalize();
        cfg
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut cfg: Self = ron::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        cfg.normalize();
        Ok(cfg)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let mut cfg = self.clone();
        cfg.normalize();
        write_atomic(path, &ron::ser::to_string_pretty(&cfg, pretty())?)?;
        Ok(())
    }

    pub fn save_user(&self) -> Result<(), ConfigError> {
        let path = greeter_config_path().ok_or(ConfigError::NoConfigDir)?;
        self.save_to(&path)
    }

    /// Serializa a configuração normalizada em RON formatado.
    pub fn to_ron_pretty(&self) -> Result<String, ConfigError> {
        let mut cfg = self.clone();
        cfg.normalize();
        Ok(ron::ser::to_string_pretty(&cfg, pretty())?)
    }
}

/// Diretório de cache do RDE (`~/.cache/rocket/rde`).
///
/// Usado para dados derivados e descartáveis (índice de aplicativos, ícones),
/// nunca para configuração.
pub fn cache_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|dir| dir.join(APP_NAMESPACE).join("rde"))
}

/// Diretório de dados do RDE (`~/.local/share/rocket/rde`).
///
/// Guarda arquivos que precisam sobreviver à limpeza de cache, como os
/// originais dos papéis de parede escolhidos pelo usuário.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join(APP_NAMESPACE).join("rde"))
}

/// Diretório dos papéis de parede originais (`.../rde/wallpapers/originals`).
pub fn wallpapers_dir() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("wallpapers").join("originals"))
}

/// Diretório de cache das versões redimensionadas por resolução.
pub fn wallpaper_cache_dir() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join("wallpapers"))
}

impl RdeConfig {
    /// Migra e valida a configuração em memória.
    ///
    /// A migração é explícita por versão: arquivos sem `schema_version` são
    /// tratados como versão 0. Nesta versão não há mudança estrutural, apenas
    /// normalização de valores.
    pub fn normalize(&mut self) {
        match self.schema_version.unwrap_or(0) {
            0 => {}
            version if version > CONFIG_SCHEMA_VERSION => tracing::warn!(
                version,
                current = CONFIG_SCHEMA_VERSION,
                "configuração criada por uma versão mais nova; campos desconhecidos serão ignorados"
            ),
            _ => {}
        }

        self.dock.normalize();
        self.top_bar.normalize();
        self.wallpaper.source = self
            .wallpaper
            .source
            .take()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty());
        self.wallpaper.original_name = self
            .wallpaper
            .original_name
            .take()
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty());

        // IDs vazios ou duplicados (ignorando caixa) quebrariam a dock.
        let mut seen = HashSet::new();
        let mut pinned = Vec::with_capacity(self.pinned_apps.len());
        for id in self.pinned_apps.drain(..) {
            let id = id.trim();
            if id.is_empty() || !seen.insert(id.to_lowercase()) {
                continue;
            }
            pinned.push(id.to_string());
        }
        self.pinned_apps = pinned;

        self.schema_version = Some(CONFIG_SCHEMA_VERSION);
    }

    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };

        // Migração única do layout antigo (`~/.config/rde/config.ron`).
        if !path.exists()
            && let Some(legacy) = legacy_config_path().filter(|legacy| legacy.is_file())
        {
            match Self::load_from(&legacy) {
                Ok(config) => {
                    if let Err(err) = config.save_to(&path) {
                        tracing::warn!(%err, "não foi possível migrar a configuração");
                    } else {
                        tracing::info!(
                            from = %legacy.display(),
                            to = %path.display(),
                            "configuração migrada para ~/.config/rocket"
                        );
                    }
                    return config;
                }
                Err(err) => {
                    tracing::warn!(path = %legacy.display(), %err, "configuração antiga inválida");
                }
            }
        }

        // Primeira execução: cria o arquivo com os padrões para que possa ser
        // editado em `~/.config/rocket/rde/config.ron`.
        if !path.is_file() {
            let mut config = Self::default();
            config.normalize();
            if let Err(err) = config.save_to(&path) {
                tracing::warn!(%err, "não foi possível criar o config.ron padrão");
            }
            return config;
        }

        match Self::load_from(&path) {
            Ok(config) => config,
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "usando configuração padrão");
                Self::default()
            }
        }
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut config: Self = ron::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        config.normalize();
        Ok(config)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let mut config = self.clone();
        config.normalize();
        write_atomic(path, &ron::ser::to_string_pretty(&config, pretty())?)?;
        Ok(())
    }

    /// Grava a configuração apenas se `revision` for mais nova que a última
    /// gravação concluída.
    ///
    /// Como o shell salva em `Task`s, duas gravações podem terminar fora de
    /// ordem. O par revisão + mutex garante que uma gravação antiga nunca
    /// sobrescreva uma mais recente.
    pub fn save_revision(&self, revision: u64) -> Result<(), ConfigError> {
        let path = config_path().ok_or(ConfigError::NoConfigDir)?;
        self.save_to_revision(&path, revision)
    }

    pub fn save_to_revision(&self, path: &Path, revision: u64) -> Result<(), ConfigError> {
        static WRITE_LOCK: std::sync::Mutex<u64> = std::sync::Mutex::new(0);

        let mut applied = WRITE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if revision <= *applied {
            return Ok(());
        }

        self.save_to(path)?;
        *applied = revision;
        Ok(())
    }
}

impl ThemeTokens {
    pub fn load() -> Self {
        let Some(path) = theme_path() else {
            return normalized_default();
        };

        if path.is_file() {
            match read_tokens(&path) {
                Ok(tokens) => return tokens,
                Err(err) => {
                    tracing::warn!(path = %path.display(), %err, "usando tema padrão");
                    return normalized_default();
                }
            }
        }

        // Migração única do layout antigo (`~/.config/rde/theme.ron`).
        if let Some(legacy) = legacy_theme_path().filter(|legacy| legacy.is_file()) {
            match read_tokens(&legacy) {
                Ok(tokens) => {
                    if let Err(err) = tokens.save() {
                        tracing::warn!(%err, "não foi possível migrar o tema");
                    } else {
                        tracing::info!(
                            from = %legacy.display(),
                            to = %path.display(),
                            "tema migrado para ~/.config/rocket"
                        );
                    }
                    return tokens;
                }
                Err(err) => {
                    tracing::warn!(path = %legacy.display(), %err, "tema antigo inválido");
                }
            }
        }

        normalized_default()
    }

    /// Carrega o tema do modo pedido, preservando personalizações.
    ///
    /// Se o arquivo ainda é exatamente o tema embutido do *outro* modo, o
    /// usuário não personalizou nada e `theme_mode` continua mandando. Essa
    /// lógica antes vivia no `main` do shell; mantê-la aqui evita duplicação.
    pub fn load_for(mode: ThemeMode) -> Self {
        let mut builtin = match mode {
            ThemeMode::Dark => Self::rde_dark(),
            ThemeMode::Light => Self::rde_light(),
        };
        builtin.normalize();

        let Some(path) = theme_path() else {
            return builtin;
        };

        if path.is_file() {
            let tokens = Self::load();
            let mut other = match mode {
                ThemeMode::Dark => Self::rde_light(),
                ThemeMode::Light => Self::rde_dark(),
            };
            other.normalize();
            if tokens == other {
                let _ = builtin.save();
                return builtin;
            }
            return tokens;
        }

        // Primeira execução: deixa o arquivo pronto para edição.
        if let Err(err) = builtin.save() {
            tracing::warn!(%err, "não foi possível criar o theme.ron padrão");
        }
        builtin
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        let path = theme_path().ok_or(ConfigError::NoConfigDir)?;
        let mut tokens = self.clone();
        tokens.normalize();
        Ok(write_atomic(
            &path,
            &ron::ser::to_string_pretty(&tokens, pretty())?,
        )?)
    }
}

fn normalized_default() -> ThemeTokens {
    let mut tokens = ThemeTokens::default();
    tokens.normalize();
    tokens
}

fn legacy_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("rde").join("config.ron"))
}

fn legacy_theme_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("rde").join("theme.ron"))
}

fn read_tokens(path: &Path) -> Result<ThemeTokens, String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let mut tokens: ThemeTokens = ron::from_str(&text).map_err(|err| err.to_string())?;
    tokens.normalize();
    Ok(tokens)
}

fn pretty() -> ron::ser::PrettyConfig {
    ron::ser::PrettyConfig::new()
        .depth_limit(4)
        .separate_tuple_members(true)
        .enumerate_arrays(true)
}

/// Grava `contents` em `path` de forma atômica: escreve num temporário irmão,
/// sincroniza com o disco e só então faz `rename`.
pub fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    write_atomic_bytes(path, contents.as_bytes())
}

/// Variante binária de [`write_atomic`] (cache serializado com `postcard`).
pub fn write_atomic_bytes(path: &Path, contents: &[u8]) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("rde");
    // Nome exclusivo por processo/chamada: duas gravações concorrentes (ex.:
    // shell + Settings) não compartilham o mesmo temporário.
    let unique = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        unique
    ));

    let result = (|| {
        use std::io::Write;
        let mut file = fs::File::create(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        // Persiste a entrada de diretório do rename (best-effort).
        if let Ok(dir) = fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_config() {
        let config = RdeConfig::default();
        let text = ron::ser::to_string_pretty(&config, pretty()).unwrap();
        let back: RdeConfig = ron::from_str(&text).unwrap();
        assert_eq!(config, back);
    }

    #[test]
    fn round_trip_theme() {
        let theme = ThemeTokens::rde_dark();
        let text = ron::ser::to_string_pretty(&theme, pretty()).unwrap();
        let back: ThemeTokens = ron::from_str(&text).unwrap();
        assert_eq!(theme, back);
    }

    #[test]
    fn normalizes_out_of_range_config() {
        let mut config = RdeConfig::default();
        config.dock.icon_size = f32::NAN;
        config.dock.margin = 9_000.0;
        config.top_bar.height = -1.0;
        config.pinned_apps = vec![
            String::new(),
            "  A  ".to_string(),
            "a".to_string(),
            "rde-files".to_string(),
        ];

        config.normalize();

        assert_eq!(config.dock.icon_size, 46.0);
        assert_eq!(config.dock.margin, 64.0);
        assert_eq!(config.top_bar.height, 24.0);
        assert_eq!(config.pinned_apps, vec!["A", "rde-files"]);
        assert_eq!(config.schema_version, Some(CONFIG_SCHEMA_VERSION));
    }

    #[test]
    fn round_trip_greeter_config() {
        let mut cfg = GreeterConfig {
            background_image: Some("  /usr/share/backgrounds/wall.png  ".to_string()),
            background_dim: 2.0,
            show_clock: false,
            theme_mode: ThemeMode::Light,
            input_radius: 100.0,
        };
        cfg.normalize();
        assert_eq!(
            cfg.background_image.as_deref(),
            Some("/usr/share/backgrounds/wall.png")
        );
        assert_eq!(cfg.background_dim, 0.85);
        assert_eq!(cfg.input_radius, 28.0);

        let text = cfg.to_ron_pretty().unwrap();
        let back: GreeterConfig = ron::from_str(&text).unwrap();
        assert_eq!(cfg, back);
    }

    #[test]
    fn migrates_config_without_schema_version() {
        // RON sem `schema_version`: lido como versão 0 e normalizado.
        let text = r#"(
            theme_mode: Dark,
            dock: (icon_size: 400.0),
            top_bar: (height: 1.0),
            pinned_apps: ["a", "A"],
        )"#;

        let mut config: RdeConfig = ron::from_str(text).unwrap();
        assert_eq!(config.schema_version, None);
        config.normalize();

        assert_eq!(config.schema_version, Some(CONFIG_SCHEMA_VERSION));
        assert_eq!(config.dock.icon_size, 54.0);
        assert_eq!(config.top_bar.height, 24.0);
        assert_eq!(config.pinned_apps, vec!["a"]);
    }

    fn tmp_leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect()
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ron");

        write_atomic(&path, "primeiro").unwrap();
        write_atomic(&path, "segundo").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "segundo");
        assert!(tmp_leftovers(dir.path()).is_empty());
    }

    #[test]
    fn atomic_write_failure_keeps_destination_and_cleans_temp() {
        let dir = tempfile::tempdir().unwrap();
        // Um diretório no destino faz o `rename` falhar (EISDIR no Linux).
        let destination = dir.path().join("destino");
        fs::create_dir(&destination).unwrap();

        assert!(write_atomic_bytes(&destination, b"nao deve gravar").is_err());
        assert!(destination.is_dir());
        assert!(tmp_leftovers(dir.path()).is_empty());
    }

    #[test]
    fn concurrent_atomic_writes_are_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ron");
        let first = "a".repeat(64 * 1024);
        let second = "b".repeat(64 * 1024);

        std::thread::scope(|scope| {
            let path_a = path.clone();
            let first = first.clone();
            scope.spawn(move || write_atomic(&path_a, &first).unwrap());

            let path_b = path.clone();
            let second = second.clone();
            scope.spawn(move || write_atomic(&path_b, &second).unwrap());
        });

        let content = fs::read_to_string(&path).unwrap();
        assert!(content == first || content == second);
        assert!(tmp_leftovers(dir.path()).is_empty());
    }

    #[test]
    fn save_normalizes_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ron");

        let mut config = RdeConfig::default();
        config.dock.icon_size = 9_000.0;
        config.dock.margin = f32::NAN;
        config.save_to(&path).unwrap();

        let saved: RdeConfig = ron::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.dock.icon_size, 54.0);
        assert_eq!(saved.dock.margin, RdeConfig::default().dock.margin);
        assert_eq!(saved.schema_version, Some(CONFIG_SCHEMA_VERSION));
    }
}
