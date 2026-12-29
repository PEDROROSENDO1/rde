//! Configuração persistente do RDE.
//!
//! Layout: `~/.config/rocket/<app>/config.ron` (ex.: `rocket/rde/config.ron`).
//! O tema do shell fica em `~/.config/rocket/rde/theme.ron`.
//!
//! A escrita é atômica (arquivo temporário + `rename`), evitando que um crash
//! no meio da gravação deixe o shell sem configuração.

use crate::autoclick_script::SCRIPT_MAX_CHARS;
use crate::night_light::NightLightConfig;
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
    /// Histórico de clipboard: ícone opcional na headerbar (memória) e
    /// permissão explícita para salvar itens fixados em disco.
    pub clipboard: ClipboardConfig,
    /// AutoClick: botão opcional na headerbar e preferências do painel.
    pub autoclick: AutoClickConfig,
    /// Papel de parede do desktop (imagem, imagem animada ou vídeo).
    pub wallpaper: WallpaperConfig,
    /// IDs de aplicativos fixados na dock, na ordem exibida.
    pub pinned_apps: Vec<String>,
    /// IDs de aplicativos ocultos no Launchpad.
    pub hidden_apps: Vec<String>,
    /// Pastas organizadas dentro do Launchpad.
    pub launchpad_folders: Vec<LaunchpadFolder>,
    /// Ordem personalizada da grade principal do Launchpad.
    ///
    /// Cada token é o ID de um aplicativo ou `folder:<id>` de uma pasta.
    /// Itens ausentes continuam aparecendo ao final (pastas antes dos apps,
    /// como no padrão), então configurações antigas seguem válidas.
    pub launchpad_order: Vec<String>,
    /// Modo luz laranja (filtro de luz azul) e programação horária.
    pub night_light: NightLightConfig,
    /// Preferências do verificador de atualizações do sistema.
    pub update: UpdateConfig,
    /// Tempos de inatividade para escurecer e bloquear a tela.
    pub screen: ScreenConfig,
}

/// Tempos de inatividade da tela, em segundos.
///
/// `0` significa "nunca" e desliga o comportamento correspondente. Os valores
/// são independentes: o bloqueio pode acontecer antes ou depois do
/// escurecimento; quando ambos estão ativos, o primeiro prazo dispara primeiro.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ScreenConfig {
    /// Segundos sem entrada antes de escurecer a tela (`0` = nunca).
    pub dim_after_secs: u32,
    /// Segundos sem entrada antes de bloquear a sessão (`0` = nunca).
    pub lock_after_secs: u32,
}

/// Limite máximo aceito para os temporizadores de inatividade (24 horas).
pub const MAX_SCREEN_TIMEOUT_SECS: u32 = 24 * 60 * 60;

impl Default for ScreenConfig {
    fn default() -> Self {
        Self {
            dim_after_secs: 120,
            lock_after_secs: 300,
        }
    }
}

impl ScreenConfig {
    /// Normaliza valores carregados de disco para a faixa segura.
    pub fn normalize(&mut self) {
        self.dim_after_secs = self.dim_after_secs.min(MAX_SCREEN_TIMEOUT_SECS);
        self.lock_after_secs = self.lock_after_secs.min(MAX_SCREEN_TIMEOUT_SECS);
    }

    /// Prazo de escurecimento em segundos, se ativo.
    pub fn dim_after(&self) -> Option<u32> {
        (self.dim_after_secs > 0).then_some(self.dim_after_secs)
    }

    /// Prazo de bloqueio em segundos, se ativo.
    pub fn lock_after(&self) -> Option<u32> {
        (self.lock_after_secs > 0).then_some(self.lock_after_secs)
    }
}

/// Formata um tempo de inatividade em segundos para exibição na interface
/// (ex.: `0` → "Nunca", `120` → "2 minutos", `90` → "1 minuto e 30 segundos").
pub fn format_inactivity_timeout(secs: u32) -> String {
    if secs == 0 {
        return "Nunca".to_string();
    }
    if secs < 60 {
        return if secs == 1 {
            "1 segundo".to_string()
        } else {
            format!("{secs} segundos")
        };
    }
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(if hours == 1 {
            "1 hora".to_string()
        } else {
            format!("{hours} horas")
        });
    }
    if minutes > 0 {
        parts.push(if minutes == 1 {
            "1 minuto".to_string()
        } else {
            format!("{minutes} minutos")
        });
    }
    if seconds > 0 {
        parts.push(if seconds == 1 {
            "1 segundo".to_string()
        } else {
            format!("{seconds} segundos")
        });
    }
    parts.join(" e ")
}

/// Preferências de atualização do RocketDesktop.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateConfig {
    /// Verifica automaticamente se há uma atualização disponível.
    pub auto_check: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

/// Prefixo de tokens de pasta em [`RdeConfig::launchpad_order`].
pub const LAUNCHPAD_FOLDER_PREFIX: &str = "folder:";

/// Token que representa uma pasta do Launchpad em `launchpad_order`.
pub fn launchpad_folder_token(folder_id: &str) -> String {
    format!("{LAUNCHPAD_FOLDER_PREFIX}{folder_id}")
}

/// Pasta do Launchpad: agrupa aplicativos que de outro modo ficariam soltos
/// na grade principal. O `id` é estável e independente do nome (que pode ser
/// renomeado pelo usuário).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct LaunchpadFolder {
    pub id: String,
    pub name: String,
    pub apps: Vec<String>,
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

/// Faixa segura da opacidade do fundo da dock.
pub const DOCK_OPACITY_MIN: f32 = 0.1;
pub const DOCK_OPACITY_MAX: f32 = 1.0;
pub const DOCK_OPACITY_DEFAULT: f32 = 0.72;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DockConfig {
    pub icon_size: f32,
    pub magnify: bool,
    pub show_running_indicators: bool,
    /// Margem entre o fim da tela e a dock.
    pub margin: f32,
    /// Opacidade do fundo translúcido da pílula (0.1–1.0).
    pub opacity: f32,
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

/// Preferências do histórico de clipboard do shell.
///
/// O histórico normal fica só em memória (no máximo 10 itens). Itens fixados
/// só são gravados em arquivo quando `allow_pinned_storage` está habilitado,
/// depois de o usuário aceitar o aviso de segurança nas Configurações.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct ClipboardConfig {
    /// Exibe o ícone na headerbar e grava os textos copiados na memória.
    pub show_history: bool,
    /// Permite salvar em disco os itens que o usuário fixar.
    pub allow_pinned_storage: bool,
}

impl ClipboardConfig {
    fn normalize(&mut self) {
        if !self.show_history {
            self.allow_pinned_storage = false;
        }
    }
}

/// Botão do mouse emitido pelo AutoClick.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum AutoClickButton {
    #[default]
    Left,
    Right,
    Middle,
}

impl AutoClickButton {
    pub const ALL: [Self; 3] = [Self::Left, Self::Right, Self::Middle];

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Esquerdo",
            Self::Right => "Direito",
            Self::Middle => "Meio",
        }
    }

    /// Nome canônico usado no script (`click left`, `click right`, ...).
    pub fn script_name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }
}

/// Modo de operação do AutoClick.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum AutoClickMode {
    /// Clique contínuo no ponteiro atual, no intervalo configurado.
    #[default]
    Continuous,
    /// Executa uma sequência programada em texto (`move`, `click`, `wait`, `repeat`).
    Script,
}

impl AutoClickMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Continuous => "Cliques",
            Self::Script => "Script",
        }
    }
}

/// Preferências do AutoClick.
///
/// O clique é emitido por um ponteiro virtual criado via `/dev/uinput`, então
/// funciona em Wayland sem depender de protocolos específicos do compositor.
/// `show_button` controla apenas a presença do botão na headerbar; o painel
/// guarda também o modo, o ritmo, o tipo de clique e o texto do script.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AutoClickConfig {
    pub show_button: bool,
    pub mode: AutoClickMode,
    /// Intervalo entre ciclos de clique, em milissegundos.
    pub interval_ms: u32,
    /// Variação aleatória aplicada ao intervalo (`± jitter_ms`).
    pub jitter_ms: u32,
    pub button: AutoClickButton,
    /// Quantidade de cliques por ciclo (1 = simples, 2 = duplo, 3 = triplo).
    pub clicks_per_cycle: u8,
    /// Tempo de espera antes de iniciar os cliques, em segundos (`0` = imediato).
    pub start_delay_secs: u32,
    /// Limite total de cliques; `0` significa sem limite.
    pub click_limit: u32,
    /// Texto do script no modo [`AutoClickMode::Script`].
    pub script: String,
}

impl Default for AutoClickConfig {
    fn default() -> Self {
        Self {
            show_button: false,
            mode: AutoClickMode::Continuous,
            interval_ms: 100,
            jitter_ms: 0,
            button: AutoClickButton::Left,
            clicks_per_cycle: 1,
            start_delay_secs: 2,
            click_limit: 1,
            script: String::new(),
        }
    }
}

impl AutoClickConfig {
    /// Limita valores carregados de disco a faixas seguras.
    pub fn normalize(&mut self) {
        self.interval_ms = self.interval_ms.clamp(10, 2_000);
        self.jitter_ms = self
            .jitter_ms
            .min(200)
            .min(self.interval_ms.saturating_sub(1));
        self.clicks_per_cycle = self.clicks_per_cycle.clamp(1, 3);
        self.start_delay_secs = self.start_delay_secs.min(86_400);
        self.click_limit = self.click_limit.min(1_000_000);
        if self.script.len() > SCRIPT_MAX_CHARS {
            let mut end = SCRIPT_MAX_CHARS;
            while !self.script.is_char_boundary(end) {
                end -= 1;
            }
            self.script.truncate(end);
        }
    }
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
            clipboard: ClipboardConfig::default(),
            autoclick: AutoClickConfig::default(),
            wallpaper: WallpaperConfig::default(),
            pinned_apps: vec![
                "rde-files".to_string(),
                "rde-settings".to_string(),
                "org.gnome.Terminal".to_string(),
            ],
            hidden_apps: Vec::new(),
            launchpad_folders: Vec::new(),
            launchpad_order: Vec::new(),
            night_light: NightLightConfig::default(),
            update: UpdateConfig::default(),
            screen: ScreenConfig::default(),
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
            opacity: DOCK_OPACITY_DEFAULT,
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
        self.opacity = clamp_finite(
            self.opacity,
            DOCK_OPACITY_MIN,
            DOCK_OPACITY_MAX,
            DOCK_OPACITY_DEFAULT,
        );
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
        self.clipboard.normalize();
        self.autoclick.normalize();
        self.night_light.normalize();
        self.screen.normalize();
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

        // Aplicativos ocultos no Launchpad: mesmas regras de IDs da dock.
        let mut hidden_seen = HashSet::new();
        let mut hidden = Vec::with_capacity(self.hidden_apps.len());
        for id in self.hidden_apps.drain(..) {
            let id = id.trim();
            if id.is_empty() || !hidden_seen.insert(id.to_lowercase()) {
                continue;
            }
            hidden.push(id.to_string());
        }
        self.hidden_apps = hidden;

        // Pastas do Launchpad: IDs/nomes válidos, sem pastas vazias e sem o
        // mesmo app em mais de uma pasta (a primeira ocorrência vence).
        let mut folder_ids = HashSet::new();
        let mut placed_apps = HashSet::new();
        let mut folders = Vec::with_capacity(self.launchpad_folders.len());
        for folder in self.launchpad_folders.drain(..) {
            let id = folder.id.trim().to_string();
            if id.is_empty() || !folder_ids.insert(id.to_lowercase()) {
                continue;
            }
            let name = folder.name.trim();
            let name = if name.is_empty() {
                "Nova pasta".to_string()
            } else {
                name.to_string()
            };
            let mut apps = Vec::with_capacity(folder.apps.len());
            for app_id in folder.apps {
                let app_id = app_id.trim();
                if app_id.is_empty() || !placed_apps.insert(app_id.to_lowercase()) {
                    continue;
                }
                apps.push(app_id.to_string());
            }
            if apps.is_empty() {
                continue;
            }
            folders.push(LaunchpadFolder { id, name, apps });
        }
        self.launchpad_folders = folders;

        // Ordem da grade principal: IDs/tokens válidos, sem duplicatas
        // (ignorando caixa). Tokens de pastas inexistentes são descartados.
        let mut order_seen = HashSet::new();
        let mut order = Vec::with_capacity(self.launchpad_order.len());
        for token in self.launchpad_order.drain(..) {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            let normalized = if let Some(folder_id) = token.strip_prefix(LAUNCHPAD_FOLDER_PREFIX) {
                let folder_id = folder_id.trim();
                if folder_id.is_empty()
                    || !self
                        .launchpad_folders
                        .iter()
                        .any(|folder| folder.id.eq_ignore_ascii_case(folder_id))
                {
                    continue;
                }
                // Usa o ID canônico da pasta (preserva a caixa original).
                self.launchpad_folders
                    .iter()
                    .find(|folder| folder.id.eq_ignore_ascii_case(folder_id))
                    .map(|folder| launchpad_folder_token(&folder.id))
                    .unwrap_or_default()
            } else {
                token.to_string()
            };
            if normalized.is_empty() || !order_seen.insert(normalized.to_lowercase()) {
                continue;
            }
            order.push(normalized);
        }
        self.launchpad_order = order;

        self.schema_version = Some(CONFIG_SCHEMA_VERSION);
    }

    /// O aplicativo está oculto no Launchpad?
    pub fn is_app_hidden(&self, id: &str) -> bool {
        self.hidden_apps
            .iter()
            .any(|hidden| hidden.eq_ignore_ascii_case(id))
    }

    /// Oculta ou reexibe um aplicativo no Launchpad.
    pub fn set_app_hidden(&mut self, id: &str, hidden: bool) {
        let id = id.trim();
        if id.is_empty() {
            return;
        }
        let position = self
            .hidden_apps
            .iter()
            .position(|current| current.eq_ignore_ascii_case(id));
        match (hidden, position) {
            (true, None) => self.hidden_apps.push(id.to_string()),
            (false, Some(index)) => {
                self.hidden_apps.remove(index);
            }
            _ => {}
        }
    }

    /// Índice da pasta que contém o aplicativo, se houver.
    pub fn folder_containing(&self, id: &str) -> Option<usize> {
        self.launchpad_folders
            .iter()
            .position(|folder| folder.apps.iter().any(|app| app.eq_ignore_ascii_case(id)))
    }

    /// Remove o aplicativo de todas as pastas. Devolve o ID da última pasta
    /// da qual ele foi removido, se havia alguma.
    ///
    /// Pastas que ficarem vazias são removidas automaticamente.
    pub fn remove_app_from_folders(&mut self, id: &str) -> Option<String> {
        let mut removed_from = None;
        let mut index = 0;
        while index < self.launchpad_folders.len() {
            let before = self.launchpad_folders[index].apps.len();
            self.launchpad_folders[index]
                .apps
                .retain(|app| !app.eq_ignore_ascii_case(id));
            if self.launchpad_folders[index].apps.len() != before {
                removed_from = Some(self.launchpad_folders[index].id.clone());
            }
            if self.launchpad_folders[index].apps.is_empty() {
                self.launchpad_folders.remove(index);
            } else {
                index += 1;
            }
        }
        removed_from
    }

    /// Adiciona o aplicativo à pasta `folder_id`, removendo-o antes de
    /// qualquer outra pasta. Devolve `false` se a pasta não existir.
    pub fn add_app_to_folder(&mut self, folder_id: &str, id: &str) -> bool {
        if !self
            .launchpad_folders
            .iter()
            .any(|folder| folder.id == folder_id)
        {
            return false;
        }
        self.remove_app_from_folders(id);
        let Some(folder) = self
            .launchpad_folders
            .iter_mut()
            .find(|folder| folder.id == folder_id)
        else {
            return false;
        };
        if !folder.apps.iter().any(|app| app.eq_ignore_ascii_case(id)) {
            folder.apps.push(id.to_string());
        }
        true
    }

    /// Cria uma pasta com os aplicativos dados, retirando-os das pastas
    /// anteriores. Devolve `false` se o ID/nome for inválido.
    pub fn create_folder(&mut self, id: &str, name: &str, apps: &[String]) -> bool {
        let id = id.trim();
        if id.is_empty()
            || self
                .launchpad_folders
                .iter()
                .any(|folder| folder.id.eq_ignore_ascii_case(id))
        {
            return false;
        }
        let mut members = Vec::new();
        for app_id in apps {
            let app_id = app_id.trim();
            if app_id.is_empty()
                || members
                    .iter()
                    .any(|current: &String| current.eq_ignore_ascii_case(app_id))
            {
                continue;
            }
            self.remove_app_from_folders(app_id);
            members.push(app_id.to_string());
        }
        if members.is_empty() {
            return false;
        }
        let name = name.trim();
        let name = if name.is_empty() {
            "Nova pasta".to_string()
        } else {
            name.to_string()
        };
        self.launchpad_folders.push(LaunchpadFolder {
            id: id.to_string(),
            name,
            apps: members,
        });
        true
    }

    /// Remove a pasta; os aplicativos voltam para a grade principal.
    pub fn dissolve_folder(&mut self, folder_id: &str) -> bool {
        let Some(index) = self
            .launchpad_folders
            .iter()
            .position(|folder| folder.id == folder_id)
        else {
            return false;
        };
        self.launchpad_folders.remove(index);
        let token = launchpad_folder_token(folder_id);
        self.launchpad_order
            .retain(|item| !item.eq_ignore_ascii_case(&token));
        true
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
    fn round_trip_autoclick_script_mode() {
        let mut config = RdeConfig::default();
        config.autoclick.mode = AutoClickMode::Script;
        config.autoclick.script = "move 10 20\nclick left 2\nwait 1s\n".to_string();
        config.autoclick.button = AutoClickButton::Right;
        let text = ron::ser::to_string_pretty(&config, pretty()).unwrap();
        let back: RdeConfig = ron::from_str(&text).unwrap();
        assert_eq!(config, back);
        assert_eq!(back.autoclick.mode, AutoClickMode::Script);
        assert_eq!(back.autoclick.script, config.autoclick.script);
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
        config.autoclick.interval_ms = 1;
        config.autoclick.jitter_ms = 9_000;
        config.autoclick.clicks_per_cycle = 9;
        config.autoclick.start_delay_secs = 500;
        config.autoclick.click_limit = 9_000_000;
        config.autoclick.script = "é".repeat(SCRIPT_MAX_CHARS);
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
        assert_eq!(config.autoclick.interval_ms, 10);
        assert_eq!(config.autoclick.jitter_ms, 9);
        assert_eq!(config.autoclick.clicks_per_cycle, 3);
        assert_eq!(config.autoclick.start_delay_secs, 500);
        assert_eq!(config.autoclick.click_limit, 1_000_000);
        assert!(config.autoclick.script.len() <= SCRIPT_MAX_CHARS);
        assert!(config.autoclick.script.chars().all(|ch| ch == 'é'));
        assert_eq!(config.pinned_apps, vec!["A", "rde-files"]);
        assert_eq!(config.schema_version, Some(CONFIG_SCHEMA_VERSION));
    }

    #[test]
    fn normalizes_launchpad_hidden_apps_and_folders() {
        let mut config = RdeConfig {
            hidden_apps: vec![
                String::new(),
                "  Calc  ".to_string(),
                "calc".to_string(),
                "Editor".to_string(),
            ],
            launchpad_folders: vec![
                LaunchpadFolder {
                    id: "".to_string(),
                    name: "inválida".to_string(),
                    apps: vec!["a".to_string()],
                },
                LaunchpadFolder {
                    id: "f1".to_string(),
                    name: "  Jogos  ".to_string(),
                    apps: vec![
                        "  app1 ".to_string(),
                        "app2".to_string(),
                        "APP1".to_string(),
                    ],
                },
                LaunchpadFolder {
                    id: "F1".to_string(),
                    name: "duplicada".to_string(),
                    apps: vec!["app3".to_string()],
                },
                LaunchpadFolder {
                    id: "f2".to_string(),
                    name: " ".to_string(),
                    apps: vec!["app2".to_string(), "app3".to_string()],
                },
                LaunchpadFolder {
                    id: "vazia".to_string(),
                    name: "vazia".to_string(),
                    apps: vec![" ".to_string()],
                },
            ],
            ..RdeConfig::default()
        };

        config.normalize();

        assert_eq!(config.hidden_apps, vec!["Calc", "Editor"]);
        assert!(config.is_app_hidden("calc"));
        assert!(config.is_app_hidden("EDITOR"));

        assert_eq!(config.launchpad_folders.len(), 2);
        assert_eq!(config.launchpad_folders[0].name, "Jogos");
        assert_eq!(config.launchpad_folders[0].apps, vec!["app1", "app2"]);
        assert_eq!(config.launchpad_folders[1].name, "Nova pasta");
        // app2 já estava na primeira pasta: a primeira ocorrência vence.
        assert_eq!(config.launchpad_folders[1].apps, vec!["app3"]);
    }

    #[test]
    fn clipboard_storage_requires_history_enabled() {
        let mut config = RdeConfig {
            clipboard: ClipboardConfig {
                show_history: false,
                allow_pinned_storage: true,
            },
            ..RdeConfig::default()
        };
        config.normalize();
        assert!(!config.clipboard.show_history);
        assert!(!config.clipboard.allow_pinned_storage);

        let mut config = RdeConfig {
            clipboard: ClipboardConfig {
                show_history: true,
                allow_pinned_storage: true,
            },
            ..RdeConfig::default()
        };
        config.normalize();
        assert!(config.clipboard.show_history);
        assert!(config.clipboard.allow_pinned_storage);
    }

    #[test]
    fn normalizes_launchpad_order() {
        let mut config = RdeConfig {
            launchpad_folders: vec![LaunchpadFolder {
                id: "F1".to_string(),
                name: "Jogos".to_string(),
                apps: vec!["a".to_string()],
            }],
            launchpad_order: vec![
                String::new(),
                "  Calc  ".to_string(),
                "calc".to_string(),
                "folder: f1 ".to_string(),
                "FOLDER:F1".to_string(),
                "folder:missing".to_string(),
                "folder:".to_string(),
                "Editor".to_string(),
            ],
            ..RdeConfig::default()
        };

        config.normalize();

        assert_eq!(
            config.launchpad_order,
            vec!["Calc", "folder:F1", "Editor"],
            "trim/dedup e token de pasta canônico"
        );
    }

    #[test]
    fn launchpad_folder_operations_keep_apps_unique() {
        let mut config = RdeConfig::default();
        config.set_app_hidden("calc", true);
        assert!(config.is_app_hidden("calc"));
        config.set_app_hidden("calc", false);
        assert!(!config.is_app_hidden("calc"));

        assert!(config.create_folder("f1", "Jogos", &["a".into(), "b".into()]));
        assert!(!config.create_folder("f1", "Outra", &["c".into()]));
        assert_eq!(config.folder_containing("a"), Some(0));

        assert!(config.add_app_to_folder("f1", "c"));
        assert_eq!(config.launchpad_folders[0].apps, vec!["a", "b", "c"]);

        assert!(config.create_folder("f2", "Trabalho", &["b".into(), "d".into()]));
        assert_eq!(config.folder_containing("b"), Some(1));
        assert_eq!(config.launchpad_folders[0].apps, vec!["a", "c"]);

        let removed = config.remove_app_from_folders("d");
        assert_eq!(removed.as_deref(), Some("f2"));
        assert_eq!(config.launchpad_folders[1].apps, vec!["b"]);

        // Remover o último app de f2 remove a pasta vazia.
        let removed = config.remove_app_from_folders("b");
        assert_eq!(removed.as_deref(), Some("f2"));
        assert!(
            config
                .launchpad_folders
                .iter()
                .all(|folder| folder.id != "f2")
        );

        assert!(config.dissolve_folder("f1"));
        assert!(config.folder_containing("a").is_none());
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
        assert_eq!(config.dock.opacity, DOCK_OPACITY_DEFAULT);
        assert_eq!(config.top_bar.height, 24.0);
        assert_eq!(config.autoclick, AutoClickConfig::default());
        assert_eq!(config.pinned_apps, vec!["a"]);
        assert_eq!(config.screen, ScreenConfig::default());
    }

    #[test]
    fn screen_inactivity_normalizes_and_never_means_disabled() {
        let mut config = RdeConfig::default();
        config.screen.dim_after_secs = 0;
        config.screen.lock_after_secs = MAX_SCREEN_TIMEOUT_SECS + 50;
        config.normalize();

        assert_eq!(config.screen.dim_after(), None);
        assert_eq!(
            config.screen.lock_after(),
            Some(MAX_SCREEN_TIMEOUT_SECS)
        );
        assert_eq!(format_inactivity_timeout(0), "Nunca");
        assert_eq!(format_inactivity_timeout(1), "1 segundo");
        assert_eq!(format_inactivity_timeout(90), "1 minuto e 30 segundos");
        assert_eq!(format_inactivity_timeout(7200), "2 horas");

        let text = ron::ser::to_string_pretty(&config, pretty()).unwrap();
        let back: RdeConfig = ron::from_str(&text).unwrap();
        assert_eq!(config, back);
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
        config.dock.opacity = 0.0;
        config.save_to(&path).unwrap();

        let saved: RdeConfig = ron::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.dock.icon_size, 54.0);
        assert_eq!(saved.dock.margin, RdeConfig::default().dock.margin);
        assert_eq!(saved.dock.opacity, DOCK_OPACITY_MIN);
        assert_eq!(saved.schema_version, Some(CONFIG_SCHEMA_VERSION));
    }
}
