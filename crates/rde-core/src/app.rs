//! Catálogo de aplicativos do desktop.
//!
//! Os arquivos `.desktop` são descobertos via `xdg` (`XDG_DATA_HOME` e
//! `XDG_DATA_DIRS`) e interpretados uma única vez no boot. O shell mantém o
//! catálogo em memória e o usa para a dock, o menu e o launchpad.

use crate::config::{cache_dir, write_atomic_bytes};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, UNIX_EPOCH};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Versão do formato do cache. Mude quando o parser mudar para invalidar
/// caches antigos automaticamente.
///
/// v3: inclui as ações de `[Desktop Action ...]` usadas pelo menu da barra.
const CACHE_VERSION: u32 = 3;
const CACHE_FILE: &str = "apps.postcard";
/// Cache maior que isso é considerado corrompido e é ignorado.
const CACHE_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Limite defensivo de entradas; um cache muito maior que isso é corrompido.
const CACHE_MAX_APPS: usize = 100_000;

#[derive(Serialize, Deserialize)]
struct AppCache {
    version: u32,
    fingerprint: u64,
    apps: Vec<DesktopApp>,
}

/// Variante emprestada usada só na escrita; evita clonar todos os apps antes de
/// serializar.
#[derive(Serialize)]
struct AppCacheRef<'a> {
    version: u32,
    fingerprint: u64,
    apps: &'a [DesktopApp],
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DesktopApp {
    /// ID estável (nome do arquivo `.desktop` sem extensão).
    pub id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub icon: String,
    pub terminal: bool,
    pub startup_wm_class: String,
    pub categories: Vec<String>,
    /// Ações declaradas em `Actions=` / `[Desktop Action ...]`. São opções
    /// específicas do app usadas pelo menu da HeaderBar.
    pub actions: Vec<DesktopAction>,
}

/// Ação extra de um aplicativo (ex.: "Nova janela", "Nova janela privativa").
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DesktopAction {
    pub id: String,
    pub name: String,
    pub exec: String,
}

impl DesktopApp {
    /// Executa o aplicativo em segundo plano, substituindo field codes do
    /// `.desktop` (`%f`, `%U`, ...). O `Exec` é dividido em argv e executado
    /// diretamente (sem `sh -c`), evitando interpretação de shell.
    ///
    /// Devolve o PID do processo iniciado para que o shell detecte rápido um
    /// app fechado antes de a janela sequer aparecer.
    pub fn launch(&self) -> io::Result<u32> {
        self.spawn_exec(&self.exec)
    }

    /// Executa uma ação declarada no próprio `.desktop`.
    pub fn launch_action(&self, action_id: &str) -> io::Result<u32> {
        let action = self
            .actions
            .iter()
            .find(|action| action.id == action_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "ação não encontrada"))?;
        self.spawn_exec(&action.exec)
    }

    fn spawn_exec(&self, exec: &str) -> io::Result<u32> {
        let command = sanitize_exec(exec);
        let mut parts = shlex::split(&command)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "comando Exec inválido"))?;
        if parts.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "comando vazio"));
        }
        let mut cmd = if self.terminal {
            terminal_command(&parts)?
        } else {
            let program = parts.remove(0);
            let mut cmd = Command::new(program);
            cmd.args(&parts);
            cmd
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Grupo próprio mantém o app vivo mesmo se o shell for reiniciado.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        spawn_detached_with_pid(cmd)
    }
}

/// Monta o comando de um app com `Terminal=true` dentro de um emulador.
///
/// Usa `$TERMINAL` quando definido; caso contrário procura os emuladores mais
/// comuns no `PATH`. Cada terminal tem sua convenção para receber o comando
/// (`-e`, `--`, `start --` ou argv direto).
fn terminal_command(argv: &[String]) -> io::Result<Command> {
    let (program, prefix) = terminal_program()?;
    let separator: &[&str] = if prefix_has_separator(&program, &prefix) {
        &[]
    } else {
        terminal_separator(&program)
    };
    let mut cmd = Command::new(&program);
    cmd.args(&prefix).args(separator).args(argv);
    Ok(cmd)
}

/// `$TERMINAL` pode já incluir `-e`, `--` ou `start`; nesse caso não repetimos
/// o separador específico do terminal.
fn prefix_has_separator(program: &str, prefix: &[String]) -> bool {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);

    prefix
        .iter()
        .any(|arg| arg == "-e" || arg == "--" || (name == "wezterm" && arg == "start"))
}

fn terminal_program() -> io::Result<(String, Vec<String>)> {
    if let Some(value) = std::env::var_os("TERMINAL") {
        let value = value.to_string_lossy();
        if let Some(mut parts) = shlex::split(&value)
            && !parts.is_empty()
        {
            let program = parts.remove(0);
            return Ok((program, parts));
        }
    }

    const CANDIDATES: &[&str] = &[
        "foot",
        "footclient",
        "kitty",
        "alacritty",
        "wezterm",
        "gnome-terminal",
        "konsole",
        "xterm",
    ];

    for candidate in CANDIDATES {
        if executable_in_path(candidate) {
            return Ok(((*candidate).to_string(), Vec::new()));
        }
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "nenhum terminal encontrado; defina $TERMINAL",
    ))
}

fn terminal_separator(program: &str) -> &'static [&'static str] {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);

    match name {
        "gnome-terminal" => &["--"],
        "wezterm" => &["start", "--"],
        // Kitty recebe o programa diretamente como argv.
        "kitty" => &[],
        _ => &["-e"],
    }
}

fn executable_in_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
}

/// Inicia `command` sem bloquear e sem deixar zumbis: uma thread leve faz
/// `wait` no filho enquanto o shell segue rodando.
pub fn spawn_detached_with_pid(mut command: Command) -> io::Result<u32> {
    let mut child = command.spawn()?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}

/// Igual a [`spawn_detached_with_pid`], mas descarta o PID.
pub fn spawn_detached(command: Command) -> io::Result<()> {
    spawn_detached_with_pid(command).map(|_| ())
}

#[derive(Debug, Clone, Default)]
pub struct AppCatalog {
    apps: Vec<DesktopApp>,
    by_id: HashMap<String, usize>,
    /// Chave de busca pré-calculada (`nome id` em minúsculas), na mesma ordem
    /// de `apps`. Evita uma alocação por app a cada tecla digitada.
    search_keys: Vec<String>,
}

impl AppCatalog {
    /// Lê todos os `.desktop` visíveis e reutiliza um índice binário
    /// (`postcard`) em `~/.cache/rocket/rde/apps.postcard` quando os `.desktop`
    /// não mudaram.
    ///
    /// O fingerprint usa caminho + tamanho + `mtime` de cada arquivo, então
    /// instalar, remover ou editar um `.desktop` invalida o cache sozinho.
    pub fn load_cached() -> Self {
        let started = Instant::now();
        let paths = desktop_paths();
        let fingerprint = fingerprint(&paths);

        if let Some(apps) = read_cache(fingerprint) {
            tracing::debug!(
                apps = apps.len(),
                elapsed = ?started.elapsed(),
                "catálogo de aplicativos carregado do cache"
            );
            return Self::from_apps(apps);
        }

        let apps = load_from_paths(paths);
        if let Err(err) = write_cache(fingerprint, &apps) {
            tracing::debug!(%err, "não foi possível gravar o cache do catálogo");
        }
        tracing::info!(
            apps = apps.len(),
            elapsed = ?started.elapsed(),
            "catálogo de aplicativos carregado"
        );

        Self::from_apps(apps)
    }

    fn from_apps(mut apps: Vec<DesktopApp>) -> Self {
        // `sort_by_cached_key` calcula a chave uma vez por app (em vez de
        // alocar `to_lowercase()` em cada comparação).
        apps.sort_by_cached_key(|app| app.name.to_lowercase());
        let by_id = apps
            .iter()
            .enumerate()
            .map(|(index, app)| (app.id.to_lowercase(), index))
            .collect();
        let search_keys = apps
            .iter()
            .map(|app| format!("{} {}", app.name, app.id).to_lowercase())
            .collect();

        Self {
            apps,
            by_id,
            search_keys,
        }
    }

    pub fn apps(&self) -> &[DesktopApp] {
        &self.apps
    }

    pub fn find(&self, id: &str) -> Option<&DesktopApp> {
        // O caso comum é o ID já vir no formato canônico do `.desktop`; evita
        // alocar uma string nova só para consultar o mapa.
        self.by_id
            .get(id)
            .or_else(|| self.by_id.get(&id.to_lowercase()))
            .and_then(|index| self.apps.get(*index))
    }

    /// Índice do aplicativo no catálogo (mesma posição de [`apps`]).
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.by_id
            .get(id)
            .or_else(|| self.by_id.get(&id.to_lowercase()))
            .copied()
    }

    /// Índices dos apps que casam com `query`, na mesma ordem de [`apps`].
    ///
    /// O shell usa isto para cachear o resultado da busca do launcher sem
    /// manter uma lista de referências com lifetime do catálogo.
    pub fn search_indices(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return (0..self.apps.len()).collect();
        }

        self.search_keys
            .iter()
            .enumerate()
            .filter(|(_, key)| key.contains(&query))
            .map(|(index, _)| index)
            .collect()
    }
}

fn desktop_paths() -> Vec<PathBuf> {
    let dirs = xdg::BaseDirectories::new();
    let mut paths = dirs.list_data_files_once("applications");

    // Alguns ambientes guardam entradas em subdiretórios (ex.: flatpak).
    for extra in [
        "applications/flatpak",
        "applications/flatpak/exports/share/applications",
    ] {
        for dir in dirs.get_data_dirs() {
            let candidate = dir.join(extra);
            if candidate.is_dir() {
                paths.extend(flat_files(&candidate));
            }
        }
    }

    paths
}

fn load_from_paths(paths: Vec<PathBuf>) -> Vec<DesktopApp> {
    let capacity = paths.len();
    let mut apps = Vec::with_capacity(capacity);
    let mut seen = HashSet::with_capacity(capacity);
    for path in paths {
        if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        // A primeira ocorrência vence (XDG_DATA_HOME antes de DATA_DIRS).
        if seen.contains(&id) {
            continue;
        }
        if let Some(app) = parse_desktop_file(&path, &id) {
            seen.insert(id);
            apps.push(app);
        }
    }
    apps
}

/// Identidade barata do conjunto de `.desktop` (caminho + tamanho + `mtime`).
fn fingerprint(paths: &[PathBuf]) -> u64 {
    let mut hasher = DefaultHasher::new();
    CACHE_VERSION.hash(&mut hasher);

    let mut sorted: Vec<&PathBuf> = paths.iter().collect();
    sorted.sort_unstable();
    for path in sorted {
        path.hash(&mut hasher);
        if let Ok(meta) = fs::metadata(path) {
            meta.len().hash(&mut hasher);
            if let Ok(modified) = meta.modified() {
                let nanos = modified
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_nanos())
                    .unwrap_or(0);
                nanos.hash(&mut hasher);
            }
        }
    }

    hasher.finish()
}

fn cache_path() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join(CACHE_FILE))
}

fn read_cache(fingerprint: u64) -> Option<Vec<DesktopApp>> {
    let path = cache_path()?;
    let meta = fs::metadata(&path).ok()?;
    if meta.len() > CACHE_MAX_BYTES {
        return None;
    }

    let bytes = fs::read(&path).ok()?;
    let cache: AppCache = postcard::from_bytes(&bytes).ok()?;
    if cache.version != CACHE_VERSION || cache.fingerprint != fingerprint {
        return None;
    }
    if cache.apps.len() > CACHE_MAX_APPS {
        tracing::debug!(
            apps = cache.apps.len(),
            "cache de apps ignorado: grande demais"
        );
        return None;
    }
    if cache
        .apps
        .iter()
        .any(|app| app.id.is_empty() || app.name.is_empty() || app.exec.is_empty())
    {
        tracing::debug!("cache de apps ignorado: entrada inválida");
        return None;
    }

    Some(cache.apps)
}

fn write_cache(fingerprint: u64, apps: &[DesktopApp]) -> std::io::Result<()> {
    let Some(path) = cache_path() else {
        return Ok(());
    };

    let cache = AppCacheRef {
        version: CACHE_VERSION,
        fingerprint,
        apps,
    };
    let bytes = postcard::to_allocvec(&cache)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;

    write_atomic_bytes(&path, &bytes)
}

fn flat_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("desktop"))
        .collect()
}

fn parse_desktop_file(path: &Path, id: &str) -> Option<DesktopApp> {
    let text = fs::read_to_string(path).ok()?;
    parse_desktop_entry(&text, id)
}

fn parse_desktop_entry(text: &str, id: &str) -> Option<DesktopApp> {
    let mut name = None;
    let mut comment = String::new();
    let mut exec = None;
    let mut icon = String::new();
    let mut terminal = false;
    let mut startup_wm_class = String::new();
    let mut categories = Vec::new();
    let mut action_ids: Vec<String> = Vec::new();
    let mut hidden = false;
    let mut no_display = false;
    let mut entry_type = None;

    /// Uma ação ainda em construção enquanto o parser percorre o arquivo.
    struct PendingAction {
        id: String,
        name: Option<String>,
        exec: Option<String>,
        hidden: bool,
        no_display: bool,
    }

    let mut pending_actions: Vec<PendingAction> = Vec::new();
    let mut current_action: Option<usize> = None;
    let mut in_entry = false;

    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            current_action = line
                .strip_prefix("[Desktop Action ")
                .and_then(|rest| rest.strip_suffix(']'))
                .map(|action_id| {
                    pending_actions.push(PendingAction {
                        id: action_id.trim().to_string(),
                        name: None,
                        exec: None,
                        hidden: false,
                        no_display: false,
                    });
                    pending_actions.len() - 1
                });
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();

        if in_entry {
            match key {
                "Type" => entry_type = Some(value.to_string()),
                "Name" => {
                    if name.is_none() {
                        name = Some(value.to_string());
                    }
                }
                "Comment" => comment = value.to_string(),
                "Exec" => exec = Some(value.to_string()),
                "Icon" => icon = value.to_string(),
                "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
                "StartupWMClass" => startup_wm_class = value.to_string(),
                "Categories" => {
                    categories = value
                        .split(';')
                        .filter(|part| !part.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
                "Actions" => {
                    action_ids = value
                        .split(';')
                        .filter(|part| !part.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
                "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
                "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
                _ => {}
            }
        } else if let Some(index) = current_action
            && let Some(action) = pending_actions.get_mut(index)
        {
            match key {
                "Name" => action.name = Some(value.to_string()),
                "Exec" => action.exec = Some(value.to_string()),
                "Hidden" => action.hidden = value.eq_ignore_ascii_case("true"),
                "NoDisplay" => action.no_display = value.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
    }

    if hidden || no_display || entry_type.as_deref() != Some("Application") {
        return None;
    }

    let name = name?;
    let exec = exec?;
    if name.trim().is_empty() || exec.trim().is_empty() {
        return None;
    }

    // Mantém a ordem declarada em `Actions=` e descarta referências quebradas.
    let actions = action_ids
        .into_iter()
        .filter_map(|action_id| {
            let action = pending_actions
                .iter()
                .find(|action| action.id == action_id)?;
            if action.hidden || action.no_display {
                return None;
            }
            let name = action.name.as_deref()?.trim();
            let exec = action.exec.as_deref()?.trim();
            (!name.is_empty() && !exec.is_empty()).then(|| DesktopAction {
                id: action.id.clone(),
                name: name.to_string(),
                exec: exec.to_string(),
            })
        })
        .collect();

    Some(DesktopApp {
        id: id.to_string(),
        name,
        comment,
        exec,
        icon,
        terminal,
        startup_wm_class,
        categories,
        actions,
    })
}

/// Remove os field codes do campo `Exec` do padrão Desktop Entry.
pub fn sanitize_exec(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            match chars.peek().copied() {
                Some('%') => {
                    chars.next();
                    out.push('%');
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

/// Trunca um rótulo preservando grafemas (emoji/acentos) e usando `…` quando
/// necessário. Retorna também se houve truncamento. Sem truncamento, devolve
/// o texto emprestado sem alocar.
pub fn truncate_label(name: &str, max_width: usize) -> (Cow<'_, str>, bool) {
    if UnicodeWidthStr::width(name) <= max_width {
        return (Cow::Borrowed(name), false);
    }

    let mut out = String::new();
    let mut width = 0usize;
    let ellipsis_width = 1usize;

    for grapheme in name.graphemes(true) {
        let grapheme_width = UnicodeWidthStr::width(grapheme);
        if width + grapheme_width + ellipsis_width > max_width {
            break;
        }
        out.push_str(grapheme);
        width += grapheme_width;
    }

    out.push('…');
    (Cow::Owned(out), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_field_codes() {
        assert_eq!(sanitize_exec("foot %f"), "foot");
        assert_eq!(sanitize_exec("app --flag=%U"), "app --flag=");
        assert_eq!(sanitize_exec("echo 100%%"), "echo 100%");
    }

    #[test]
    fn terminal_separator_matches_common_terminals() {
        assert_eq!(terminal_separator("/usr/bin/foot"), &["-e"]);
        assert_eq!(terminal_separator("alacritty"), &["-e"]);
        assert_eq!(terminal_separator("gnome-terminal"), &["--"]);
        assert_eq!(terminal_separator("wezterm"), &["start", "--"]);
        assert_eq!(terminal_separator("kitty"), &[] as &[&str]);
    }

    #[test]
    fn terminal_prefix_avoids_duplicate_separator() {
        assert!(!prefix_has_separator("foot", &[]));
        assert!(prefix_has_separator("foot", &["-e".to_string()]));
        assert!(prefix_has_separator("gnome-terminal", &["--".to_string()]));
        assert!(prefix_has_separator("wezterm", &["start".to_string()]));
        assert!(!prefix_has_separator("kitty", &[]));
    }

    #[test]
    fn truncates_wide_labels() {
        let (label, truncated) = truncate_label("um nome bem comprido", 10);
        assert!(truncated);
        assert!(label.ends_with('…'));
        assert!(UnicodeWidthStr::width(label.as_ref()) <= 10);
    }

    #[test]
    fn parses_supported_desktop_fields() {
        let text = r#"
[Desktop Entry]
Type=Application
Name=Exemplo
Name[pt_BR]=Exemplo localizado
Comment=Teste de parser
Exec=env FOO=bar /usr/bin/exemplo --file="a b" %U
Icon=exemplo
Terminal=true
StartupWMClass=exemplo
Categories=Utility;Development;
"#;

        let app = parse_desktop_entry(text, "org.example.Exemplo").unwrap();

        assert_eq!(app.id, "org.example.Exemplo");
        // Nomes localizados ainda não são escolhidos; o genérico é o fallback.
        assert_eq!(app.name, "Exemplo");
        assert_eq!(app.comment, "Teste de parser");
        assert_eq!(app.exec, r#"env FOO=bar /usr/bin/exemplo --file="a b" %U"#);
        assert_eq!(app.icon, "exemplo");
        assert!(app.terminal);
        assert_eq!(app.startup_wm_class, "exemplo");
        assert_eq!(app.categories, vec!["Utility", "Development"]);
        assert!(app.actions.is_empty());
    }

    #[test]
    fn parses_desktop_actions_in_declared_order() {
        let text = r#"
[Desktop Entry]
Type=Application
Name=Navegador
Exec=navegador %U
Actions=private;new-window;broken;hidden;

[Desktop Action new-window]
Name=Nova janela
Exec=navegador --new-window

[Desktop Action private]
Name=Nova janela privativa
Exec=navegador --private-window

[Desktop Action hidden]
Name=Oculta
Exec=navegador --hidden
Hidden=true
"#;

        let app = parse_desktop_entry(text, "org.example.Navegador").unwrap();
        assert_eq!(app.actions.len(), 2);
        assert_eq!(app.actions[0].id, "private");
        assert_eq!(app.actions[0].name, "Nova janela privativa");
        assert_eq!(app.actions[1].exec, "navegador --new-window");
    }

    #[test]
    fn ignores_hidden_nodisplay_and_non_application() {
        let base = "[Desktop Entry]\nName=App\nExec=app\n";

        let hidden = format!("{base}Type=Application\nHidden=true\n");
        assert!(parse_desktop_entry(&hidden, "hidden").is_none());

        let no_display = format!("{base}Type=Application\nNoDisplay=true\n");
        assert!(parse_desktop_entry(&no_display, "no-display").is_none());

        let link = format!("{base}Type=Link\n");
        assert!(parse_desktop_entry(&link, "link").is_none());

        let missing_type = base;
        assert!(parse_desktop_entry(missing_type, "missing-type").is_none());
    }

    #[test]
    fn ignores_keys_outside_desktop_entry_group() {
        let text = r#"
[Desktop Entry]
Type=Application
Name=App
Exec=app

[Desktop Action New]
Name=Nova janela
Exec=app --new
Hidden=true
NoDisplay=true
"#;

        let app = parse_desktop_entry(text, "app").unwrap();
        assert_eq!(app.name, "App");
        assert_eq!(app.exec, "app");
    }

    #[test]
    fn rejects_missing_or_empty_name_and_exec() {
        let missing_name = "[Desktop Entry]\nType=Application\nExec=app\n";
        assert!(parse_desktop_entry(missing_name, "app").is_none());

        let missing_exec = "[Desktop Entry]\nType=Application\nName=App\n";
        assert!(parse_desktop_entry(missing_exec, "app").is_none());

        let empty_values = r#"
[Desktop Entry]
Type=Application
Name=
Exec=
"#;
        assert!(parse_desktop_entry(empty_values, "app").is_none());
    }

    #[test]
    fn sanitizes_and_splits_quoted_exec() {
        let exec = r#"env FOO=bar flatpak run org.example.App --file="a b" %U"#;
        let clean = sanitize_exec(exec);
        assert_eq!(
            clean,
            r#"env FOO=bar flatpak run org.example.App --file="a b""#
        );

        let argv = shlex::split(&clean).unwrap();
        assert_eq!(
            argv,
            vec![
                "env",
                "FOO=bar",
                "flatpak",
                "run",
                "org.example.App",
                "--file=a b",
            ]
        );
    }

    #[test]
    fn cache_round_trip() {
        let apps = vec![DesktopApp {
            id: "org.example.App".to_string(),
            name: "Exemplo".to_string(),
            comment: "teste".to_string(),
            exec: "exemplo %U".to_string(),
            icon: "exemplo".to_string(),
            terminal: false,
            startup_wm_class: String::new(),
            categories: vec!["Utility".to_string()],
            actions: Vec::new(),
        }];
        let cache = AppCache {
            version: CACHE_VERSION,
            fingerprint: 42,
            apps: apps.clone(),
        };

        let bytes = postcard::to_allocvec(&cache).unwrap();
        let back: AppCache = postcard::from_bytes(&bytes).unwrap();

        assert_eq!(back.version, CACHE_VERSION);
        assert_eq!(back.fingerprint, 42);
        assert_eq!(back.apps, apps);

        // A escrita usa a variante emprestada; o formato deve ser idêntico.
        let borrowed = AppCacheRef {
            version: CACHE_VERSION,
            fingerprint: 42,
            apps: &apps,
        };
        let bytes = postcard::to_allocvec(&borrowed).unwrap();
        let back: AppCache = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(back.apps, apps);
    }

    #[test]
    fn search_indices_respects_order_and_case() {
        fn app(id: &str, name: &str) -> DesktopApp {
            DesktopApp {
                id: id.to_string(),
                name: name.to_string(),
                comment: String::new(),
                exec: id.to_string(),
                icon: id.to_string(),
                terminal: false,
                startup_wm_class: String::new(),
                categories: Vec::new(),
                actions: Vec::new(),
            }
        }

        let catalog = AppCatalog::from_apps(vec![
            app("org.example.Terminal", "Terminal"),
            app("org.example.Files", "Arquivos"),
        ]);

        // Ordenado por nome: Arquivos (0), Terminal (1).
        assert_eq!(catalog.search_indices(""), vec![0, 1]);
        assert_eq!(catalog.search_indices("term"), vec![1]);
        assert_eq!(catalog.search_indices("ARQUIVOS"), vec![0]);
        assert_eq!(
            catalog
                .find("ORG.EXAMPLE.TERMINAL")
                .map(|app| app.id.as_str()),
            Some("org.example.Terminal")
        );
    }
}
