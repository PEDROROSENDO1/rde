//! Instalador do RocketDesktop (RDE).
//!
//! Este binário é intencionalmente independente do shell, da UI e do
//! compositor: não depende de `iced`, `rde-ui` nem de `pila`. Assim ele pode
//! ser compilado e executado mesmo antes da pilha gráfica estar pronta.
//!
//! Build:
//! ```text
//! cargo build --release --workspace
//! ```
//!
//! Resultado:
//! ```text
//! target/release/install-rde
//! ```

use anyhow::{Context, Result, bail};
use clap::Parser;
use std::collections::HashSet;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Binário obrigatório do shell.
const SHELL_BIN: &str = "rde";
const SHELL_IMPL_BIN: &str = "rde-shell";
/// Aplicativos opcionais. O instalador instala apenas os que existirem.
const OPTIONAL_BINS: &[&str] = &[
    "rde-settings",
    "rde-files",
    "rde-tasks",
    "rde-terminal",
    "rde-editor",
    "rde-polkit-agent",
    "rde-greeter",
    "rde-lock",
    "rde-wallpaper",
];
/// Script que inicia a sessão Wayland.
const SESSION_SCRIPT: &str = "rde-session";
/// Binário do greeter.
const GREETER_BIN: &str = "rde-greeter";
/// Script wrapper do greeter para o greetd.
const GREETER_SESSION_SCRIPT: &str = "rde-greeter-session";
/// Configuração do compositor pila/rpila usada apenas pelo greeter.
const GREETER_COMPOSITOR_CONFIG: &str = "rde-greeter.toml";
/// Regra Polkit que autoriza o usuário `greeter` às ações de energia do logind.
const GREETER_POLKIT_RULE: &str = "49-rde-greeter.rules";
const GREETER_POLKIT_RULE_PATH: &str = "/etc/polkit-1/rules.d/49-rde-greeter.rules";
/// Serviço PAM do bloqueador nativo (`rde-lock`).
const LOCK_BIN: &str = "rde-lock";
const LOCK_PAM_SERVICE_PATH: &str = "/etc/pam.d/rde-lock";
/// Regra udev que dá ao usuário ativo acesso ao `/dev/uinput` (AutoClick).
const UINPUT_UDEV_RULE: &str = "60-rde-uinput.rules";
const UINPUT_UDEV_RULE_PATH: &str = "/etc/udev/rules.d/60-rde-uinput.rules";
const GREETD_DIR: &str = "/etc/greetd";
const SYSTEM_RDE_DIR: &str = "/etc/rde";
/// Entrada de sessão lida por GDM/SDDM/greetd.
const SESSION_DESKTOP: &str = "rde.desktop";
/// Entradas .desktop de aplicativos.
const APP_DESKTOPS: &[(&str, &str)] = &[
    ("rde-settings", "rde-settings.desktop"),
    ("rde-files", "rde-files.desktop"),
    ("rde-tasks", "rde-tasks.desktop"),
    ("rde-terminal", "rde-terminal.desktop"),
    ("rde-editor", "rde-editor.desktop"),
];

/// Grupo de pacotes oficiais do Arch Linux usado pelo desktop.
struct PackageGroup {
    label: &'static str,
    packages: &'static [&'static str],
}

/// Catálogo de dependências oficiais do Arch Linux para o RocketDesktop.
///
/// O `install-rde` instala estes pacotes com `pacman -S --needed` (elevando
/// com `sudo`/`pkexec` quando necessário). Pacotes específicos de hardware
/// (`vulkan-intel`, `vulkan-radeon`, `vulkan-swrast`), o compositor
/// `pila`/`rpila` e pacotes de terceiros não entram aqui: ficam documentados
/// como instalação separada.
const ARCH_PACKAGE_GROUPS: &[PackageGroup] = &[
    PackageGroup {
        label: "Base gráfica e compilação",
        packages: &[
            "base-devel",
            "pkgconf",
            "clang",
            "rustup",
            "wayland",
            "libxkbcommon",
            "systemd-libs",
            "mesa",
            "libx11",
            "libxcursor",
        ],
    },
    PackageGroup {
        label: "Sessão, login e captura",
        packages: &[
            "greetd",
            "pam",
            "grim",
            "slurp",
            "libnotify",
            "xdg-desktop-portal",
            "xdg-desktop-portal-wlr",
        ],
    },
    PackageGroup {
        label: "Áudio, vídeo e energia",
        packages: &[
            "pipewire",
            "pipewire-pulse",
            "wireplumber",
            "ffmpeg",
            "power-profiles-daemon",
            "brightnessctl",
        ],
    },
    PackageGroup {
        label: "Polkit, discos e formatos",
        packages: &[
            "polkit",
            "udisks2",
            "util-linux",
            "e2fsprogs",
            "btrfs-progs",
            "dosfstools",
            "exfatprogs",
            "ntfs-3g",
        ],
    },
    PackageGroup {
        label: "Arquivos, compressão e discos virtuais",
        packages: &[
            "libarchive",
            "unzip",
            "zip",
            "p7zip",
            "tar",
            "gzip",
            "bzip2",
            "xz",
            "zstd",
            "fuse2",
            "fuse3",
            "sshfs",
            "openssh",
            "xdg-utils",
            "glib2",
            "poppler",
            "ghostscript",
        ],
    },
    PackageGroup {
        label: "Configurações e sistema",
        packages: &["networkmanager", "bluez", "bluez-utils", "shadow"],
    },
];

#[derive(Parser, Debug)]
#[command(
    name = "install-rde",
    version,
    about = "Instalador do RocketDesktop (RDE)",
    long_about = "Instala o shell, os aplicativos e os arquivos de sessão do \
                  RocketDesktop. Por padrão instala em /usr/local e exige root; \
                  use --user para instalar em ~/.local sem sudo."
)]
struct Cli {
    /// Instala somente para o usuário atual, em ~/.local.
    #[arg(long, conflicts_with = "prefix")]
    user: bool,

    /// Prefixo de instalação (ex.: /opt/rde).
    #[arg(long, value_name = "DIR", conflicts_with = "user")]
    prefix: Option<PathBuf>,

    /// Raiz do repositório. Detectada automaticamente a partir do binário.
    #[arg(long, value_name = "DIR")]
    source: Option<PathBuf>,

    /// Diretório que contém os binários compilados.
    #[arg(long, value_name = "DIR")]
    bin_dir: Option<PathBuf>,

    /// Mostra o plano, mas não altera nada no sistema.
    #[arg(long)]
    dry_run: bool,

    /// Não pede confirmação.
    #[arg(long, short = 'y')]
    yes: bool,

    /// Remove os arquivos instalados. Configurações do usuário são preservadas.
    #[arg(long)]
    uninstall: bool,

    /// Não instala a sessão Wayland nem arquivos .desktop.
    #[arg(long)]
    no_desktop: bool,

    /// Mostra o estado das dependências de tempo de execução e sai.
    #[arg(long)]
    check_deps: bool,

    /// Não tenta instalar dependências ausentes do Arch Linux.
    #[arg(long)]
    skip_deps: bool,

    /// Instala as dependências oficiais do Arch Linux via pacman (`--needed`) e sai.
    #[arg(long, visible_alias = "install-packages", conflicts_with_all = ["check_deps", "uninstall", "reinstall"])]
    install_deps: bool,

    /// Recompila o workspace em release e reinstala todos os arquivos atualizados.
    #[arg(long, visible_alias = "update", conflicts_with = "uninstall")]
    reinstall: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    User,
    SystemDefault,
    Custom,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::User => "usuário (~/.local)",
            Self::SystemDefault => "sistema (/usr/local)",
            Self::Custom => "prefixo customizado",
        }
    }
}

struct InstallPaths {
    prefix: PathBuf,
    bin: PathBuf,
    applications: PathBuf,
    wayland_sessions: PathBuf,
    mode: Mode,
}

impl InstallPaths {
    fn resolve(cli: &Cli) -> Result<Self> {
        let mode = if cli.user {
            Mode::User
        } else if cli.prefix.is_some() {
            Mode::Custom
        } else {
            Mode::SystemDefault
        };
        let home = (mode == Mode::User).then(home_dir).transpose()?;
        let data_home = home.as_deref().map(xdg_data_home);
        Self::resolve_with(cli, home, data_home)
    }

    fn resolve_with(cli: &Cli, home: Option<PathBuf>, data_home: Option<PathBuf>) -> Result<Self> {
        let mode = if cli.user {
            Mode::User
        } else if cli.prefix.is_some() {
            Mode::Custom
        } else {
            Mode::SystemDefault
        };

        let prefix = match mode {
            Mode::User => home
                .ok_or_else(|| anyhow::anyhow!("HOME não definido; use --prefix DIR"))?
                .join(".local"),
            Mode::Custom => cli.prefix.clone().expect("prefix validado pelo clap"),
            Mode::SystemDefault => PathBuf::from("/usr/local"),
        };

        let (applications, wayland_sessions) = match mode {
            Mode::User => {
                // Respeita XDG_DATA_HOME no modo usuário, para o catálogo do
                // RDE e gerenciadores de apps encontrarem os .desktop.
                let data = data_home.unwrap_or_else(|| prefix.join("share"));
                (data.join("applications"), data.join("wayland-sessions"))
            }
            Mode::Custom => (
                prefix.join("share/applications"),
                prefix.join("share/wayland-sessions"),
            ),
            Mode::SystemDefault => (
                prefix.join("share/applications"),
                // Gerenciadores de login procuram sessões do sistema em
                // /usr/share/wayland-sessions, não em /usr/local/share.
                PathBuf::from("/usr/share/wayland-sessions"),
            ),
        };

        Ok(Self {
            bin: prefix.join("bin"),
            applications,
            prefix,
            wayland_sessions,
            mode,
        })
    }
}

fn xdg_data_home(home: &Path) -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local").join("share"))
}

#[derive(Debug)]
struct Action {
    src: PathBuf,
    dest: PathBuf,
    mode: u32,
    kind: &'static str,
    /// Conteúdo gerado pelo instalador (ex.: `.desktop` com `Exec=` absoluto).
    /// Quando `None`, o arquivo de `src` é copiado.
    contents: Option<String>,
    /// Dono (uid, gid) para arquivos de configuração do usuário criados por
    /// uma instalação via sudo.
    owner: Option<(u32, u32)>,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("\nerro: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let paths = InstallPaths::resolve(&cli)?;

    print_header(&paths, &cli);

    if cli.check_deps {
        print_dependency_report();
        return Ok(());
    }

    if cli.install_deps {
        return install_dependencies_action(&cli);
    }

    // Desinstalar e verificar dependências não precisam do repositório: o
    // binário instalado pode ser executado de qualquer diretório.
    if cli.uninstall {
        return uninstall(&cli, &paths);
    }

    let repo = resolve_repo(cli.source.as_deref())?;
    ensure_system_permission(&paths, cli.dry_run)?;
    if !cli.skip_deps {
        maybe_install_missing_dependencies(&cli)?;
    }

    if cli.reinstall {
        rebuild_workspace(&repo, cli.dry_run)?;
    }

    let bin_dir = match &cli.bin_dir {
        Some(dir) => dir.clone(),
        None => repo.join("target").join("release"),
    };
    let bin_dir = bin_dir.canonicalize().with_context(|| {
        format!(
            "diretório de binários não encontrado: {}",
            bin_dir.display()
        )
    })?;

    let configure_greetd = should_configure_greetd(&paths, &bin_dir, cli.no_desktop);
    let mut actions = build_plan(&repo, &bin_dir, &paths, cli.no_desktop, configure_greetd)?;
    let mut pila_config: Option<PathBuf> = None;
    if !cli.no_desktop {
        match pila_config_target(&paths) {
            Ok((config_path, owner)) => {
                if let Some(action) = build_pila_config_action(&paths, &config_path, owner)? {
                    pila_config = Some(config_path);
                    actions.push(action);
                }
            }
            Err(err) => {
                eprintln!("aviso: não foi possível localizar a configuração do Pila: {err}");
            }
        }
    }
    if actions.is_empty() {
        bail!(
            "nada para instalar: nenhum componente encontrado em {}",
            bin_dir.display()
        );
    }

    print_plan(&actions, cli.dry_run);
    confirm(&cli, &actions)?;
    if configure_greetd && !cli.dry_run {
        backup_greetd_config()?;
    }
    install(&actions, &paths, cli.dry_run)?;
    if configure_greetd && !cli.dry_run {
        finalize_greeter_system()?;
    }
    if let Some(path) = pila_config.filter(|_| !cli.dry_run) {
        validate_pila_config(&path);
    }
    print_success(&paths, configure_greetd, cli.dry_run);
    if !cli.dry_run {
        print_dependency_warnings();
    }
    Ok(())
}

fn print_header(paths: &InstallPaths, cli: &Cli) {
    println!("RocketDesktop — instalador");
    println!("  modo:       {}", paths.mode.label());
    println!("  prefixo:    {}", paths.prefix.display());
    println!("  binários:   {}", paths.bin.display());
    println!("  apps:       {}", paths.applications.display());
    println!("  sessões:    {}", paths.wayland_sessions.display());
    if cli.dry_run {
        println!("  modo seco:  nenhuma alteração será feita");
    }
    println!();
}

fn rebuild_workspace(repo: &Path, dry_run: bool) -> Result<()> {
    if dry_run {
        println!(
            "[dry-run] Recompilaria o workspace: cargo build --release --workspace (em {})",
            repo.display()
        );
        return Ok(());
    }

    println!("Recompilando o workspace em modo release...");
    let status = if is_root()
        && let Ok(sudo_user) = std::env::var("SUDO_USER")
        && !sudo_user.trim().is_empty()
        && sudo_user != "root"
    {
        // Sob sudo, roda o cargo como o usuário original para manter as
        // permissões de target/ e encontrar o toolchain em ~/.cargo/bin.
        let mut cmd = Command::new("sudo");
        cmd.args(["-u", &sudo_user, "-H"]);
        if let Some(cargo) = find_user_cargo(&sudo_user) {
            cmd.arg(cargo);
        } else {
            cmd.arg("cargo");
        }
        cmd.args(["build", "--release", "--workspace"])
            .current_dir(repo)
            .status()
            .context("executando cargo build via sudo -u")?
    } else {
        Command::new("cargo")
            .args(["build", "--release", "--workspace"])
            .current_dir(repo)
            .status()
            .context("executando cargo build --release --workspace")?
    };

    if !status.success() {
        bail!("falha ao recompilar o workspace ({status})");
    }
    println!();
    Ok(())
}

fn find_user_cargo(username: &str) -> Option<PathBuf> {
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let mut fields = line.split(':');
        let name = fields.next()?;
        if name != username {
            continue;
        }
        let home = fields.nth(4)?;
        let candidate = Path::new(home).join(".cargo/bin/cargo");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn resolve_repo(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        let path = path
            .canonicalize()
            .with_context(|| format!("não encontrei o diretório {}", path.display()))?;
        if !path.join("Cargo.toml").is_file() {
            bail!(
                "{} não parece ser a raiz do repositório (falta Cargo.toml)",
                path.display()
            );
        }
        return Ok(path);
    }

    // current_exe() costuma ser <repo>/target/release/install-rde. Subimos até
    // achar a raiz do workspace.
    if let Ok(exe) = std::env::current_exe() {
        let mut current = exe.parent();
        while let Some(dir) = current {
            if dir.join("Cargo.toml").is_file() && dir.join("apps").is_dir() {
                return Ok(dir.to_path_buf());
            }
            current = dir.parent();
        }
    }

    let cwd = std::env::current_dir().context("obtendo o diretório atual")?;
    if cwd.join("Cargo.toml").is_file() {
        Ok(cwd)
    } else {
        bail!(
            "não consegui localizar a raiz do repositório. \
             Rode a partir do repositório ou use --source DIR"
        )
    }
}

fn home_dir() -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    home.ok_or_else(|| anyhow::anyhow!("HOME não definido; use --prefix DIR"))
}

fn ensure_system_permission(paths: &InstallPaths, dry_run: bool) -> Result<()> {
    if dry_run {
        return Ok(());
    }
    if paths.mode == Mode::SystemDefault && !is_root() {
        bail!(
            "instalação em /usr/local exige root.\n\
             Use: sudo target/release/install-rde\n\
             Ou:  target/release/install-rde --user\n\
             Ou:  target/release/install-rde --prefix /opt/rde"
        );
    }
    Ok(())
}

/// Detecta automaticamente se o ambiente está pronto para configurar o `greetd`
/// com o `rde-greeter` por padrão (instalação de sistema + `rde-greeter`
/// compilado + `greetd` e `pila`/`rpila` instalados + usuário `greeter`).
fn should_configure_greetd(paths: &InstallPaths, bin_dir: &Path, no_desktop: bool) -> bool {
    if no_desktop || paths.mode != Mode::SystemDefault {
        return false;
    }
    if !bin_dir.join(GREETER_BIN).is_file() {
        return false;
    }
    if !Path::new(GREETD_DIR).is_dir() || !command_exists("greetd") {
        eprintln!(
            "aviso: greetd não detectado no sistema; pulando configuração automática de {GREETD_DIR}"
        );
        return false;
    }
    if !command_exists("pila") && !command_exists("rpila") {
        eprintln!(
            "aviso: compositor pila/rpila não encontrado; pulando configuração automática de {GREETD_DIR}"
        );
        return false;
    }
    let has_greeter_user = fs::read_to_string("/etc/passwd")
        .unwrap_or_default()
        .lines()
        .any(|line| line.split(':').next() == Some("greeter"));
    if !has_greeter_user {
        eprintln!(
            "aviso: usuário 'greeter' não encontrado em /etc/passwd; pulando configuração de {GREETD_DIR}"
        );
        return false;
    }
    true
}

fn is_root() -> bool {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: geteuid() não tem efeitos colaterais e pode ser chamada de
    // qualquer thread.
    unsafe { geteuid() == 0 }
}

fn build_plan(
    repo: &Path,
    bin_dir: &Path,
    paths: &InstallPaths,
    no_desktop: bool,
    configure_greetd: bool,
) -> Result<Vec<Action>> {
    let mut actions = Vec::new();

    let shell = bin_dir.join(SHELL_BIN);
    if !shell.is_file() {
        bail!(
            "binário obrigatório não encontrado: {}\n\
             Rode: cargo build --release --workspace",
            shell.display()
        );
    }
    add_binary(&mut actions, &shell, &paths.bin, SHELL_IMPL_BIN);
    actions.push(Action {
        src: shell,
        dest: paths.bin.join(SHELL_BIN),
        mode: 0o755,
        kind: "launcher do shell",
        contents: Some(shell_wrapper_script(&paths.bin.join(SHELL_IMPL_BIN))),
        owner: None,
    });

    for name in OPTIONAL_BINS {
        let src = bin_dir.join(name);
        if src.is_file() {
            add_binary(&mut actions, &src, &paths.bin, name);
        } else {
            eprintln!(
                "aviso: {name} não encontrado em {}; pulando",
                bin_dir.display()
            );
        }
    }

    if no_desktop {
        return Ok(actions);
    }

    let extra = repo.join("extra");
    let session_script = extra.join(SESSION_SCRIPT);
    if session_script.is_file() {
        actions.push(Action {
            src: session_script,
            dest: paths.bin.join(SESSION_SCRIPT),
            mode: 0o755,
            kind: "script de sessão",
            contents: None,
            owner: None,
        });
    } else {
        eprintln!(
            "aviso: {} não existe; a sessão Wayland não será instalada",
            session_script.display()
        );
    }

    let session_desktop = extra.join("desktop").join(SESSION_DESKTOP);
    if session_desktop.is_file() {
        let content = desktop_with_absolute_exec(&session_desktop, SESSION_SCRIPT, &paths.bin)?;
        actions.push(Action {
            src: session_desktop,
            dest: paths.wayland_sessions.join(SESSION_DESKTOP),
            mode: 0o644,
            kind: "sessão Wayland",
            contents: Some(content),
            owner: None,
        });
    }

    for (binary, desktop) in APP_DESKTOPS {
        if bin_dir.join(binary).is_file() {
            let src = extra.join("desktop").join(desktop);
            if src.is_file() {
                let content = desktop_with_absolute_exec(&src, binary, &paths.bin)?;
                actions.push(Action {
                    src,
                    dest: paths.applications.join(desktop),
                    mode: 0o644,
                    kind: "atalho de aplicativo",
                    contents: Some(content),
                    owner: None,
                });
            }
        }
    }

    if paths.mode == Mode::SystemDefault
        && bin_dir.join(LOCK_BIN).is_file()
        && Path::new("/etc/pam.d").is_dir()
    {
        actions.push(Action {
            src: extra.join("pam").join("rde-lock"),
            dest: PathBuf::from(LOCK_PAM_SERVICE_PATH),
            mode: 0o644,
            kind: "serviço PAM do bloqueio",
            contents: Some(include_str!("../../../extra/pam/rde-lock").to_string()),
            owner: None,
        });
    }

    let udev_rule = extra.join("udev").join(UINPUT_UDEV_RULE);
    if paths.mode == Mode::SystemDefault && udev_rule.is_file() {
        actions.push(Action {
            src: udev_rule,
            dest: PathBuf::from(UINPUT_UDEV_RULE_PATH),
            mode: 0o644,
            kind: "regra udev do uinput",
            contents: Some(include_str!("../../../extra/udev/60-rde-uinput.rules").to_string()),
            owner: None,
        });
    }

    let extra_greetd = extra.join("greetd");
    let has_greeter_bin = bin_dir.join(GREETER_BIN).is_file();
    if has_greeter_bin {
        let greeter_session = extra_greetd.join(GREETER_SESSION_SCRIPT);
        if greeter_session.is_file() {
            actions.push(Action {
                src: greeter_session,
                dest: paths.bin.join(GREETER_SESSION_SCRIPT),
                mode: 0o755,
                kind: "sessão do greeter",
                contents: None,
                owner: None,
            });
        }
    }

    if configure_greetd {
        let greeter_toml = extra_greetd.join(GREETER_COMPOSITOR_CONFIG);
        if !greeter_toml.is_file() {
            bail!(
                "arquivo de configuração do greeter não encontrado: {}",
                greeter_toml.display()
            );
        }
        actions.push(Action {
            src: greeter_toml.clone(),
            dest: Path::new(GREETD_DIR).join(GREETER_COMPOSITOR_CONFIG),
            mode: 0o644,
            kind: "config greeter",
            contents: None,
            owner: None,
        });

        actions.push(Action {
            src: extra_greetd.join(GREETER_POLKIT_RULE),
            dest: PathBuf::from(GREETER_POLKIT_RULE_PATH),
            mode: 0o644,
            kind: "regra polkit do greeter",
            contents: Some(include_str!("../../../extra/greetd/49-rde-greeter.rules").to_string()),
            owner: None,
        });

        let session_cmd = paths.bin.join(GREETER_SESSION_SCRIPT);
        let greetd_config = format!(
            "# Gerenciado pelo install-rde.\n\
             [terminal]\n\
             vt = 1\n\
             switch = true\n\n\
             [general]\n\
             source_profile = true\n\n\
             [default_session]\n\
             command = \"{}\"\n\
             user = \"greeter\"\n",
            session_cmd.display()
        );
        actions.push(Action {
            src: greeter_toml,
            dest: Path::new(GREETD_DIR).join("config.toml"),
            mode: 0o644,
            kind: "config greetd",
            contents: Some(greetd_config),
            owner: None,
        });
    }

    Ok(actions)
}

fn add_binary(actions: &mut Vec<Action>, src: &Path, bin: &Path, name: &str) {
    actions.push(Action {
        src: src.to_path_buf(),
        dest: bin.join(name),
        mode: 0o755,
        kind: "binário",
        contents: None,
        owner: None,
    });
}

/// Informação do usuário alvo para configurar o Pila (`/etc/passwd`).
fn passwd_entry(username: &str) -> Option<(PathBuf, u32, u32)> {
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let mut fields = line.split(':');
        if fields.next() != Some(username) {
            continue;
        }
        let _password = fields.next()?;
        let uid = fields.next()?.parse().ok()?;
        let gid = fields.next()?.parse().ok()?;
        let _gecos = fields.next()?;
        let home = fields.next()?;
        if home.is_empty() {
            return None;
        }
        return Some((PathBuf::from(home), uid, gid));
    }
    None
}

/// Caminho de `~/.config/pila/config.toml` do usuário que está instalando.
///
/// Sob `sudo`, aponta para o usuário original (`SUDO_USER`) e devolve
/// `(uid, gid)` para corrigir a posse do arquivo/diretórios criados.
fn pila_config_target(paths: &InstallPaths) -> Result<(PathBuf, Option<(u32, u32)>)> {
    let mut from_sudo = false;
    let mut owner = None;
    let home = if paths.mode != Mode::User && is_root() {
        let sudo_user = std::env::var("SUDO_USER").unwrap_or_default();
        let sudo_user = sudo_user.trim();
        if !sudo_user.is_empty()
            && sudo_user != "root"
            && let Some((home, uid, gid)) = passwd_entry(sudo_user)
        {
            from_sudo = true;
            owner = Some((uid, gid));
            home
        } else {
            home_dir()?
        }
    } else {
        home_dir()?
    };

    let config_home = if !from_sudo
        && let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty())
    {
        let path = PathBuf::from(xdg);
        if path.is_absolute() {
            path
        } else {
            home.join(".config")
        }
    } else {
        home.join(".config")
    };
    Ok((config_home.join("pila").join("config.toml"), owner))
}

/// Comando que o Pila executa no atalho de launcher. Usa quoting POSIX porque
/// o Pila roda o comando através de `sh -c`.
fn pila_launcher_command(rde_bin: &Path) -> String {
    format!(
        "{} toggle-launcher",
        posix_quote(&rde_bin.to_string_lossy())
    )
}

fn shell_wrapper_script(impl_bin: &Path) -> String {
    let quoted = posix_quote(&impl_bin.to_string_lossy());
    format!(
        "#!/bin/sh\nif [ \"$#\" -eq 0 ]; then\n    exec {quoted} --layershell\nfi\nexec {quoted} \"$@\"\n"
    )
}

fn posix_quote(value: &str) -> String {
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-+".contains(&b))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn toml_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04X}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn find_unquoted_eq(s: &str) -> Option<usize> {
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some('"') => {
                if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = None;
                }
            }
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '=' => return Some(index),
                _ => {}
            },
            _ => {}
        }
    }
    None
}

fn find_unquoted_hash(s: &str) -> Option<usize> {
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some('"') => {
                if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = None;
                }
            }
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '#' => return Some(index),
                _ => {}
            },
            _ => {}
        }
    }
    None
}

/// Reconhece `launcher = ...` no nível raiz e devolve indentação e comentário
/// final para preservar formatação ao trocar só o valor.
fn parse_root_launcher_line(content: &str) -> Option<(String, String)> {
    let indent_len = content.len() - content.trim_start().len();
    let indent = &content[..indent_len];
    let trimmed = &content[indent_len..];
    let eq = find_unquoted_eq(trimmed)?;
    let key = trimmed[..eq].trim();
    let key = if key.len() >= 2
        && ((key.starts_with('"') && key.ends_with('"'))
            || (key.starts_with('\'') && key.ends_with('\'')))
    {
        &key[1..key.len() - 1]
    } else {
        key
    };
    if key != "launcher" {
        return None;
    }
    let rest = &trimmed[eq + 1..];
    let comment = find_unquoted_hash(rest)
        .map(|hash| format!(" {}", &rest[hash..]))
        .unwrap_or_default();
    Some((indent.to_string(), comment))
}

/// Define `launcher` no topo do `config.toml` do Pila preservando comentários,
/// o restante do arquivo e a formatação. Devolve `None` se nada mudou.
fn apply_pila_launcher(text: &str, command: &str) -> Option<String> {
    let desired = format!("launcher = {}", toml_quote(command));
    let raw_lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut launcher_index = None;
    let mut first_table = None;
    let mut in_root = true;

    for (index, raw) in raw_lines.iter().enumerate() {
        let content = raw.trim_end_matches('\n').trim_end_matches('\r');
        let trimmed = content.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            if first_table.is_none() {
                first_table = Some(index);
            }
            in_root = false;
            continue;
        }
        if !in_root {
            continue;
        }
        if let Some((indent, comment)) = parse_root_launcher_line(content) {
            launcher_index = Some((index, indent, comment));
            break;
        }
    }

    if let Some((index, indent, comment)) = launcher_index {
        let raw = raw_lines[index];
        let newline = if raw.ends_with("\r\n") {
            "\r\n"
        } else if raw.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let mut output = String::with_capacity(text.len() + desired.len());
        for (current, raw) in raw_lines.iter().enumerate() {
            if current == index {
                output.push_str(&indent);
                output.push_str(&desired);
                output.push_str(&comment);
                output.push_str(newline);
            } else {
                output.push_str(raw);
            }
        }
        return (output != text).then_some(output);
    }

    if let Some(table_index) = first_table {
        let mut output = String::with_capacity(text.len() + desired.len() + 8);
        for (index, raw) in raw_lines.iter().enumerate() {
            if index == table_index {
                if !output.is_empty() && !output.ends_with('\n') {
                    output.push('\n');
                }
                if !output.is_empty() && !output.ends_with("\n\n") {
                    output.push('\n');
                }
                output.push_str(&desired);
                output.push('\n');
                output.push('\n');
            }
            output.push_str(raw);
        }
        return Some(output);
    }

    let mut output = text.to_string();
    if !output.is_empty() {
        if !output.ends_with('\n') {
            output.push('\n');
        }
        if !output.ends_with("\n\n") {
            output.push('\n');
        }
    }
    output.push_str(&desired);
    output.push('\n');
    Some(output)
}

fn split_line_ending(raw: &str) -> (&str, &str) {
    if let Some(body) = raw.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = raw.strip_suffix('\n') {
        (body, "\n")
    } else {
        (raw, "")
    }
}

/// Migra ações antigas de `snap` no `[bindings]` do Pila para a sintaxe
/// atual (`snap-toward <direção>`), ignorando comentários e outros valores.
fn migrate_pila_snap_bindings(text: &str) -> Option<String> {
    let mut output = String::with_capacity(text.len());
    let mut changed = false;
    let mut in_bindings = false;

    for raw in text.split_inclusive('\n') {
        let (body, newline) = split_line_ending(raw);
        let trimmed = body.trim_start();
        if trimmed.starts_with('[') {
            let table = trimmed[1..].split(']').next().unwrap_or("").trim();
            in_bindings = !trimmed.starts_with("[[") && table == "bindings";
            output.push_str(raw);
            continue;
        }
        if in_bindings && !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some(eq) = find_unquoted_eq(body) {
                let rest = &body[eq + 1..];
                let comment_at = find_unquoted_hash(rest).unwrap_or(rest.len());
                let value_part = &rest[..comment_at];
                let value_trimmed = value_part.trim();
                let replacement = match value_trimmed {
                    "\"snap left\"" | "'snap left'" => Some("\"snap-toward left\""),
                    "\"snap right\"" | "'snap right'" => Some("\"snap-toward right\""),
                    "\"snap up\"" | "'snap up'" => Some("\"snap-toward up\""),
                    "\"snap down\"" | "'snap down'" => Some("\"snap-toward down\""),
                    _ => None,
                };
                if let Some(replacement) = replacement {
                    let leading = &value_part[..value_part.len() - value_part.trim_start().len()];
                    let trailing = &value_part[value_part.trim_end().len()..];
                    output.push_str(&body[..eq + 1]);
                    output.push_str(leading);
                    output.push_str(replacement);
                    output.push_str(trailing);
                    output.push_str(&rest[comment_at..]);
                    output.push_str(newline);
                    changed = true;
                    continue;
                }
            }
        }
        output.push_str(raw);
    }

    changed.then_some(output)
}

/// Final do valor TOML que começa em `text` (array, string ou escalar).
fn toml_value_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let first = bytes.iter().position(|b| !b.is_ascii_whitespace())?;
    if first >= bytes.len() {
        return None;
    }
    if bytes[first] == b'[' {
        let mut depth = 0usize;
        let mut quote = None;
        let mut escaped = false;
        let mut comment = false;
        for (idx, ch) in text[first..].char_indices() {
            if comment {
                if ch == '\n' {
                    comment = false;
                }
                continue;
            }
            match quote {
                Some('"') => {
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '"' {
                        quote = None;
                    }
                }
                Some('\'') => {
                    if ch == '\'' {
                        quote = None;
                    }
                }
                Some(_) => {}
                None => match ch {
                    '"' | '\'' => quote = Some(ch),
                    '#' => comment = true,
                    '[' => depth += 1,
                    ']' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return Some(first + idx + ch.len_utf8());
                        }
                    }
                    _ => {}
                },
            }
        }
        return None;
    }
    if bytes[first] == b'"' || bytes[first] == b'\'' {
        let quote = bytes[first] as char;
        let mut escaped = false;
        for (idx, ch) in text[first + 1..].char_indices() {
            if quote == '"' {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    return Some(first + 1 + idx + 1);
                }
            } else if ch == quote {
                return Some(first + 1 + idx + 1);
            }
        }
        return None;
    }
    let end = text[first..]
        .find(|ch: char| ch == '\n' || ch == '\r' || ch == '#')
        .map(|pos| first + pos)
        .unwrap_or(text.len());
    Some(text[first..end].trim_end().len() + first)
}

/// Intervalo do valor de uma atribuição no nível raiz (`autostart = ...`).
fn root_assignment_value_range(text: &str, wanted_key: &str) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    for raw in text.split_inclusive('\n') {
        let (body, _) = split_line_ending(raw);
        let trimmed = body.trim_start();
        if trimmed.starts_with('[') {
            break;
        }
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some(eq) = find_unquoted_eq(body) {
                let key = body[..eq].trim();
                let key = if key.len() >= 2
                    && ((key.starts_with('"') && key.ends_with('"'))
                        || (key.starts_with('\'') && key.ends_with('\'')))
                {
                    &key[1..key.len() - 1]
                } else {
                    key
                };
                if key == wanted_key {
                    let start = offset + eq + 1;
                    let lead = text[start..].len() - text[start..].trim_start().len();
                    let value_start = start + lead;
                    let end = toml_value_end(&text[value_start..])? + value_start;
                    return Some((value_start, end));
                }
            }
        }
        offset += raw.len();
    }
    None
}

/// Remove apenas entradas legadas do shell PenguinDE do `autostart` raiz,
/// preservando outras entradas e o restante do arquivo.
fn migrate_pila_autostart(text: &str) -> Option<String> {
    let parsed: toml::Value = toml::from_str(text).ok()?;
    let autostart = parsed.get("autostart")?.as_array()?;
    let kept: Vec<toml::Value> = autostart
        .iter()
        .filter(|entry| {
            let Some(value) = entry.as_str() else {
                return true;
            };
            value.trim() != "penguimde"
        })
        .cloned()
        .collect();
    if kept.len() == autostart.len() {
        return None;
    }
    let (start, end) = root_assignment_value_range(text, "autostart")?;
    let replacement = toml::Value::Array(kept).to_string();
    let mut output = String::with_capacity(text.len() + replacement.len());
    output.push_str(&text[..start]);
    output.push_str(&replacement);
    output.push_str(&text[end..]);
    Some(output)
}

/// Atualiza o `config.toml` do Pila para o RocketDesktop: launcher do RDE,
/// bindings `snap` antigos e remoção do autostart legado do PenguinDE.
fn apply_pila_config(text: &str, command: &str) -> Option<String> {
    let mut output = text.to_string();
    let mut changed = false;
    if let Some(next) = apply_pila_launcher(&output, command) {
        output = next;
        changed = true;
    }
    if let Some(next) = migrate_pila_snap_bindings(&output) {
        output = next;
        changed = true;
    }
    if let Some(next) = migrate_pila_autostart(&output) {
        output = next;
        changed = true;
    }
    changed.then_some(output)
}

fn build_pila_config_action(
    paths: &InstallPaths,
    config_path: &Path,
    owner: Option<(u32, u32)>,
) -> Result<Option<Action>> {
    let command = pila_launcher_command(&paths.bin.join(SHELL_BIN));
    let existing = if config_path.exists() {
        fs::read_to_string(config_path)
            .with_context(|| format!("lendo {}", config_path.display()))?
    } else {
        String::new()
    };
    let Some(contents) = apply_pila_config(&existing, &command) else {
        return Ok(None);
    };
    Ok(Some(Action {
        src: config_path.to_path_buf(),
        dest: config_path.to_path_buf(),
        mode: 0o644,
        kind: "config do Pila",
        contents: Some(contents),
        owner,
    }))
}

fn validate_pila_config(path: &Path) {
    if !command_exists("pila") {
        return;
    }
    if let Ok(status) = Command::new("pila")
        .args(["--check-config", "--config"])
        .arg(path)
        .status()
        && !status.success()
    {
        eprintln!(
            "aviso: pila --check-config retornou erro para {}",
            path.display()
        );
    }
}

/// Reescreve o `Exec=` de uma entrada `.desktop` para o binário instalado em
/// `bin_dir` (caminho absoluto). Assim os atalhos funcionam em `--user`,
/// `--prefix` e em sessões cujo `PATH` não inclui o diretório de instalação.
fn desktop_with_absolute_exec(source: &Path, binary: &str, bin_dir: &Path) -> Result<String> {
    let text = fs::read_to_string(source).with_context(|| format!("lendo {}", source.display()))?;
    let exec_path = desktop_quote(&bin_dir.join(binary).to_string_lossy());
    let mut found = false;
    let mut out = String::with_capacity(text.len() + exec_path.len());
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Exec=") {
            found = true;
            let rest = rest.trim();
            let args = rest
                .strip_prefix(binary)
                .map(str::trim_start)
                .filter(|args| args.is_empty() || args.starts_with('%') || args.starts_with('-'))
                .unwrap_or("");
            if args.is_empty() {
                out.push_str(&format!("Exec={exec_path}\n"));
            } else {
                out.push_str(&format!("Exec={exec_path} {args}\n"));
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !found {
        bail!(
            "{} não contém uma linha Exec= para reescrever",
            source.display()
        );
    }
    Ok(out)
}

/// Aspas seguidas das regras da spec Desktop Entry para o campo `Exec`.
fn desktop_quote(value: &str) -> String {
    let mut quoted = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' | '"' | '`' | '$' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

fn print_plan(actions: &[Action], dry_run: bool) {
    let prefix = if dry_run { "[dry-run] " } else { "" };
    println!("{prefix}Plano de instalação:");
    for action in actions {
        if action.src == action.dest {
            println!("  {prefix}+ {:<18} {}", action.kind, action.dest.display());
        } else {
            println!(
                "  {prefix}+ {:<18} {} -> {}",
                action.kind,
                action.src.display(),
                action.dest.display()
            );
        }
    }
    println!();
}

fn confirm(cli: &Cli, actions: &[Action]) -> Result<()> {
    if cli.yes || cli.dry_run {
        return Ok(());
    }
    if !io::stdin().is_terminal() {
        bail!("entrada não interativa; use --yes para confirmar");
    }

    print!("Instalar {} arquivo(s)? [s/N] ", actions.len());
    io::stdout().flush().context("escrevendo pergunta")?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .context("lendo resposta")?;
    if !matches!(
        answer.trim().to_lowercase().as_str(),
        "s" | "sim" | "y" | "yes"
    ) {
        bail!("instalação cancelada");
    }
    Ok(())
}

fn install(actions: &[Action], paths: &InstallPaths, dry_run: bool) -> Result<()> {
    for action in actions {
        if dry_run {
            continue;
        }
        if let Some(parent) = action.dest.parent() {
            create_dir_all_owned(parent, action.owner)?;
        }
        // Grava num temporário no mesmo diretório e renomeia: evita cópia
        // parcial e permite substituir binários que estão em execução
        // (o `rename` troca o inode sem ETXTBSY).
        let tmp = temp_sibling(&action.dest);
        let write_result = match &action.contents {
            Some(contents) => fs::write(&tmp, contents),
            None => fs::copy(&action.src, &tmp).map(|_| ()),
        };
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(err).with_context(|| {
                format!(
                    "copiando {} para {}",
                    action.src.display(),
                    action.dest.display()
                )
            });
        }
        let permissions = fs::Permissions::from_mode(action.mode);
        if let Err(err) = fs::set_permissions(&tmp, permissions) {
            let _ = fs::remove_file(&tmp);
            return Err(err)
                .with_context(|| format!("ajustando permissões de {}", action.dest.display()));
        }
        if let Err(err) = fs::rename(&tmp, &action.dest) {
            let _ = fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("instalando {}", action.dest.display()));
        }
        if let Some((uid, gid)) = action.owner
            && is_root()
        {
            std::os::unix::fs::chown(&action.dest, Some(uid), Some(gid))
                .with_context(|| format!("ajustando dono de {}", action.dest.display()))?;
        }
    }

    if !dry_run {
        update_desktop_database(&paths.applications);
        if paths.mode == Mode::SystemDefault && Path::new(UINPUT_UDEV_RULE_PATH).is_file() {
            reload_udev_rules();
        }
    }
    Ok(())
}

fn create_dir_all_owned(dir: &Path, owner: Option<(u32, u32)>) -> Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut current = dir;
    while !current.exists() {
        missing.push(current.to_path_buf());
        let Some(parent) = current.parent() else {
            break;
        };
        if parent.as_os_str().is_empty() {
            break;
        }
        current = parent;
    }
    fs::create_dir_all(dir).with_context(|| format!("criando diretório {}", dir.display()))?;
    if let Some((uid, gid)) = owner
        && is_root()
    {
        for created in missing.into_iter().rev() {
            std::os::unix::fs::chown(&created, Some(uid), Some(gid))
                .with_context(|| format!("ajustando dono de {}", created.display()))?;
        }
    }
    Ok(())
}

fn reload_udev_rules() {
    if !command_exists("udevadm") {
        return;
    }
    let _ = Command::new("udevadm")
        .args(["control", "--reload-rules"])
        .status();
    let _ = Command::new("udevadm")
        .args([
            "trigger",
            "--subsystem-match=misc",
            "--sysname-match=uinput",
        ])
        .status();
}

fn temp_sibling(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rde".to_string());
    dest.with_file_name(format!(".{name}.rde-tmp-{}", std::process::id()))
}

fn backup_greetd_config() -> Result<()> {
    let config = Path::new(GREETD_DIR).join("config.toml");
    if !config.is_file() {
        return Ok(());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = Path::new(GREETD_DIR).join(format!("config.toml.bak.{stamp}"));
    fs::copy(&config, &backup)
        .with_context(|| format!("fazendo backup de {}", config.display()))?;
    println!("Backup do greetd: {}", backup.display());
    Ok(())
}

fn finalize_greeter_system() -> Result<()> {
    let rde_dir = Path::new(SYSTEM_RDE_DIR);
    fs::create_dir_all(rde_dir)
        .with_context(|| format!("criando diretório {}", rde_dir.display()))?;
    fs::set_permissions(rde_dir, fs::Permissions::from_mode(0o755))
        .with_context(|| format!("ajustando permissões de {}", rde_dir.display()))?;

    let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let has_greeter_user = passwd
        .lines()
        .any(|line| line.split(':').next() == Some("greeter"));
    if !has_greeter_user {
        bail!("o usuário 'greeter' não existe; o pacote greetd deveria criá-lo");
    }

    if command_exists("usermod")
        && let Ok(output) = Command::new("id").args(["-nG", "greeter"]).output()
    {
        let groups = String::from_utf8_lossy(&output.stdout);
        if !groups.split_whitespace().any(|g| g == "video") {
            let status = Command::new("usermod")
                .args(["-aG", "video", "greeter"])
                .status();
            if let Ok(s) = status
                && s.success()
            {
                println!("Usuário 'greeter' adicionado ao grupo video.");
            }
        }
    }

    let greeter_toml = Path::new(GREETD_DIR).join(GREETER_COMPOSITOR_CONFIG);
    if command_exists("pila")
        && let Ok(status) = Command::new("pila")
            .args(["--check-config", "--config"])
            .arg(&greeter_toml)
            .status()
        && !status.success()
    {
        eprintln!(
            "aviso: pila --check-config retornou erro para {}",
            greeter_toml.display()
        );
    }

    Ok(())
}

fn uninstall(cli: &Cli, paths: &InstallPaths) -> Result<()> {
    ensure_system_permission(paths, cli.dry_run)?;

    let mut files = Vec::new();
    files.push(paths.bin.join(SHELL_BIN));
    files.push(paths.bin.join(SHELL_IMPL_BIN));
    for name in OPTIONAL_BINS {
        files.push(paths.bin.join(name));
    }
    files.push(paths.bin.join(SESSION_SCRIPT));
    files.push(paths.bin.join(GREETER_SESSION_SCRIPT));
    files.push(paths.wayland_sessions.join(SESSION_DESKTOP));
    for (_, desktop) in APP_DESKTOPS {
        files.push(paths.applications.join(desktop));
    }
    if paths.mode == Mode::SystemDefault {
        files.push(Path::new(GREETD_DIR).join(GREETER_COMPOSITOR_CONFIG));
        files.push(PathBuf::from(GREETER_POLKIT_RULE_PATH));
        files.push(PathBuf::from(LOCK_PAM_SERVICE_PATH));
        files.push(PathBuf::from(UINPUT_UDEV_RULE_PATH));
    }

    let prefix = if cli.dry_run { "[dry-run] " } else { "" };
    println!("{prefix}Removendo arquivos instalados:");
    let mut removed = 0usize;
    for file in files {
        if !file.exists() {
            continue;
        }
        println!("  {prefix}- {}", file.display());
        if !cli.dry_run {
            fs::remove_file(&file).with_context(|| format!("removendo {}", file.display()))?;
        }
        removed += 1;
    }

    if removed == 0 {
        println!("  nada encontrado em {}", paths.prefix.display());
    }

    if !cli.dry_run {
        update_desktop_database(&paths.applications);
        if paths.mode == Mode::SystemDefault && removed > 0 {
            reload_udev_rules();
        }
    }

    println!();
    println!(
        "Configurações em ~/.config/rocket, caches e AppImages instalados pelo rde-files foram preservados."
    );
    Ok(())
}

fn update_desktop_database(applications: &Path) {
    if !applications.is_dir() {
        return;
    }
    if let Ok(status) = Command::new("update-desktop-database")
        .arg(applications)
        .status()
        && !status.success()
    {
        eprintln!("aviso: update-desktop-database retornou {status}");
    }
}

fn command_exists(name: &str) -> bool {
    if let Some(path) = std::env::var_os("PATH")
        && std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
    {
        return true;
    }
    [
        "/usr/local/sbin",
        "/usr/local/bin",
        "/usr/sbin",
        "/usr/bin",
        "/sbin",
        "/bin",
    ]
    .iter()
    .any(|dir| Path::new(dir).join(name).is_file())
}

// ---------------------------------------------------------------------------
// Dependências no Arch Linux (pacman)
// ---------------------------------------------------------------------------

fn arch_packages() -> Vec<&'static str> {
    let mut seen = HashSet::new();
    let mut packages = Vec::new();
    for group in ARCH_PACKAGE_GROUPS {
        for package in group.packages {
            if seen.insert(*package) {
                packages.push(*package);
            }
        }
    }
    packages
}

/// Pacotes que podem ser substituídos por outra implementação já instalada.
///
/// No Arch, `rust` e `rustup` entram em conflito, então quem já tem o
/// toolchain pelo pacote `rust` não precisa instalar `rustup`.
const PACKAGE_ALTERNATIVES: &[(&str, &[&str])] = &[("rustup", &["rust", "cargo"])];

fn package_satisfied(package: &str, installed: &HashSet<String>) -> bool {
    if installed.contains(package) {
        return true;
    }
    PACKAGE_ALTERNATIVES
        .iter()
        .find(|(name, _)| *name == package)
        .is_some_and(|(_, alternatives)| alternatives.iter().any(|alt| installed.contains(*alt)))
}

fn missing_from_installed(installed: &HashSet<String>) -> Vec<&'static str> {
    arch_packages()
        .into_iter()
        .filter(|package| !package_satisfied(package, installed))
        .collect()
}

fn installed_pacman_packages() -> Option<HashSet<String>> {
    let output = Command::new("pacman")
        .arg("-Qq")
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

fn system_missing_arch_packages() -> Option<Vec<&'static str>> {
    if !command_exists("pacman") {
        return None;
    }
    let installed = installed_pacman_packages()?;
    Some(missing_from_installed(&installed))
}

fn print_package_groups(packages: &[&str]) {
    for group in ARCH_PACKAGE_GROUPS {
        let mut selected = Vec::new();
        for package in group.packages {
            if packages.contains(package) {
                selected.push(*package);
            }
        }
        if !selected.is_empty() {
            println!("  - {}: {}", group.label, selected.join(" "));
        }
    }
}

fn print_missing_packages(packages: &[&str]) {
    println!();
    println!(
        "Dependências do RocketDesktop ausentes ({} pacote(s)):",
        packages.len()
    );
    print_package_groups(packages);
}

fn pacman_args(packages: &[&str]) -> Vec<String> {
    let mut args = vec![
        "-S".to_string(),
        "--needed".to_string(),
        "--noconfirm".to_string(),
    ];
    args.extend(packages.iter().map(|package| (*package).to_string()));
    args
}

fn pacman_display_command(packages: &[&str]) -> String {
    let mut parts = Vec::new();
    if !is_root() {
        if command_exists("sudo") {
            parts.push("sudo".to_string());
        } else if command_exists("pkexec") {
            parts.push("pkexec".to_string());
        }
    }
    parts.push("pacman".to_string());
    parts.extend(pacman_args(packages));
    parts.join(" ")
}

fn build_pacman_command(packages: &[&str]) -> Result<Command> {
    let mut command = if is_root() {
        Command::new("pacman")
    } else if command_exists("sudo") {
        let mut command = Command::new("sudo");
        command.arg("pacman");
        command
    } else if command_exists("pkexec") {
        let mut command = Command::new("pkexec");
        command.arg("pacman");
        command
    } else {
        bail!(
            "pacman encontrado, mas nem sudo nem pkexec estão disponíveis para elevar privilégios"
        );
    };
    command.args(pacman_args(packages));
    Ok(command)
}

fn confirm_packages(cli: &Cli, count: usize, required: bool) -> Result<bool> {
    if cli.yes {
        return Ok(true);
    }
    if !io::stdin().is_terminal() {
        if required {
            bail!("entrada não interativa; use --yes para confirmar a instalação dos pacotes");
        }
        return Ok(false);
    }
    print!("Instalar {count} pacote(s) com pacman? [s/N] ");
    io::stdout().flush().context("escrevendo pergunta")?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .context("lendo resposta")?;
    Ok(matches!(
        answer.trim().to_lowercase().as_str(),
        "s" | "sim" | "y" | "yes"
    ))
}

fn run_pacman_install(packages: &[&str], cli: &Cli) -> Result<()> {
    if packages.is_empty() {
        println!("Todas as dependências do RocketDesktop já estão instaladas.");
        return Ok(());
    }
    if cli.dry_run {
        println!("[dry-run] Executaria: {}", pacman_display_command(packages));
        return Ok(());
    }
    let display = pacman_display_command(packages);
    println!("Executando: {display}");
    let mut command = build_pacman_command(packages)?;
    let status = command.status().context("executando pacman")?;
    if !status.success() {
        bail!(
            "pacman não conseguiu instalar todas as dependências (código {status}).\n\
             Se algum pacote não foi encontrado, atualize o sistema com: sudo pacman -Syu\n\
             Depois rode novamente: install-rde --install-deps --yes"
        );
    }
    println!("Dependências instaladas com pacman.");
    Ok(())
}

fn install_dependencies_action(cli: &Cli) -> Result<()> {
    if !command_exists("pacman") {
        bail!(
            "pacman não encontrado: a instalação automática de dependências é exclusiva do Arch Linux e derivados."
        );
    }
    let Some(missing) = system_missing_arch_packages() else {
        bail!("não foi possível consultar os pacotes instalados com `pacman -Qq`");
    };
    if missing.is_empty() {
        println!("Todas as dependências oficiais do RocketDesktop já estão instaladas.");
        return Ok(());
    }
    print_missing_packages(&missing);
    if !cli.dry_run && !confirm_packages(cli, missing.len(), true)? {
        bail!("instalação de dependências cancelada");
    }
    run_pacman_install(&missing, cli)?;
    if !cli.dry_run {
        println!("\nDependências oficiais do RocketDesktop instaladas.");
    }
    Ok(())
}

/// Detecta pacotes oficiais ausentes e oferece instalá-los via pacman.
///
/// Com `--yes` a instalação é automática; em terminal interativo pergunta uma
/// vez; sem terminal e sem `--yes` apenas avisa e segue. O `--install-deps`
/// continua disponível para instalar os pacotes sem reinstalar os arquivos.
fn maybe_install_missing_dependencies(cli: &Cli) -> Result<()> {
    if !command_exists("pacman") {
        if !cli.dry_run {
            eprintln!(
                "aviso: pacman não encontrado; instale as dependências manualmente (veja o README)."
            );
        }
        return Ok(());
    }
    let Some(missing) = system_missing_arch_packages() else {
        if !cli.dry_run {
            eprintln!(
                "aviso: não foi possível consultar pacotes com `pacman -Qq`; pulando instalação automática de dependências."
            );
        }
        return Ok(());
    };
    if missing.is_empty() {
        return Ok(());
    }
    print_missing_packages(&missing);
    if cli.dry_run {
        return run_pacman_install(&missing, cli);
    }
    if !confirm_packages(cli, missing.len(), false)? {
        println!(
            "aviso: dependências ausentes não foram instaladas; rode depois: sudo {} --install-deps --yes",
            executable_hint()
        );
        return Ok(());
    }
    run_pacman_install(&missing, cli)
}

/// Monta o relatório de dependências usando um predicado de existência de
/// comando (testável sem alterar o PATH do processo).
fn dependency_report(has: &dyn Fn(&str) -> bool) -> Vec<(bool, String)> {
    let has_any = |names: &[&str]| names.iter().any(|name| has(name));
    let mut lines = Vec::new();

    // Sessão Wayland.
    if has_any(&["pila", "rpila"]) {
        lines.push((
            true,
            "Sessão Wayland: compositor pila/rpila encontrado".to_string(),
        ));
    } else {
        lines.push((
            false,
            "Sessão Wayland: pila/rpila não encontrado no PATH — rde-session não inicia"
                .to_string(),
        ));
    }

    // rde-files: abrir arquivos/pastas com aplicativo padrão.
    if has_any(&["xdg-open", "gio"]) {
        lines.push((true, "rde-files: abrir arquivos (xdg-open/gio)".to_string()));
    } else {
        lines.push((
            false,
            "rde-files: instale xdg-utils (xdg-open) ou glib2 (gio) para abrir arquivos"
                .to_string(),
        ));
    }

    // rde-files: discos e partições.
    let disk_tools = ["lsblk", "mount", "umount", "wipefs", "sh"];
    let missing_disk: Vec<&str> = disk_tools.into_iter().filter(|tool| !has(tool)).collect();
    if missing_disk.is_empty() {
        lines.push((
            true,
            "rde-files: discos e partições (lsblk, mount, umount, wipefs)".to_string(),
        ));
    } else {
        lines.push((
            false,
            format!(
                "rde-files: faltam ferramentas de disco: {} (instale util-linux)",
                missing_disk.join(", ")
            ),
        ));
    }
    let has_udisks2 = has("udisksctl")
        || Path::new("/usr/share/dbus-1/system-services/org.freedesktop.UDisks2.service").is_file()
        || Path::new("/usr/lib/systemd/system/udisks2.service").is_file();
    if has_udisks2 {
        lines.push((
            true,
            "rde-files: montar/desmontar sem senha via UDisks2 (udisks2)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-files: instale udisks2 para montar/desmontar dispositivos sem senha (fallback: pkexec/sudo) — no Arch: sudo pacman -S udisks2".to_string(),
        ));
    }
    if has_any(&["pkexec", "sudo"]) {
        lines.push((
            true,
            "rde-files: elevação para formatar e fallback de montagem (pkexec ou sudo)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-files: formatar/fallback de montagem precisam de pkexec (Polkit) ou sudo"
                .to_string(),
        ));
    }
    if has("sshfs") && has("ssh") && has_any(&["fusermount3", "fusermount"]) {
        lines.push((
            true,
            "rde-files: discos virtuais SSH/SFTP (sshfs + OpenSSH + FUSE)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-files: discos virtuais SSH/SFTP precisam de sshfs, openssh e fuse3 — no Arch: sudo pacman -S sshfs openssh fuse3"
                .to_string(),
        ));
    }
    let has_polkit_agent_helper = Path::new("/usr/lib/polkit-1/polkit-agent-helper-1").is_file()
        || Path::new("/run/polkit/agent-helper.socket").exists();
    if has_polkit_agent_helper {
        lines.push((
            true,
            "RocketDesktop: diálogo Polkit nativo (rde-polkit-agent + polkit)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "diálogo Polkit: instale polkit (no Arch: sudo pacman -S polkit) para autenticação gráfica de pkexec/UDisks2"
                .to_string(),
        ));
    }
    let has_pam = Path::new("/usr/lib/libpam.so.0").is_file()
        || Path::new("/usr/lib64/libpam.so.0").is_file()
        || Path::new("/lib/x86_64-linux-gnu/libpam.so.0").is_file()
        || Path::new("/usr/lib/x86_64-linux-gnu/libpam.so.0").is_file();
    if has_pam {
        lines.push((
            true,
            "RocketDesktop: bloqueio de sessão com senha via PAM (rde-lock)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "bloqueio de sessão: libpam ausente — instale pam (no Arch: sudo pacman -S pam)"
                .to_string(),
        ));
    }
    if Path::new("/dev/uinput").exists() {
        lines.push((
            true,
            "AutoClick: mouse virtual via /dev/uinput (Wayland)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "AutoClick: /dev/uinput ausente; carregue o módulo uinput (sudo modprobe uinput) — no Arch: kernel já inclui uinput"
                .to_string(),
        ));
    }

    let format_tools: [(&str, &[&str], &str); 5] = [
        ("Ext4", &["mkfs.ext4"], "e2fsprogs"),
        ("Btrfs", &["mkfs.btrfs"], "btrfs-progs"),
        ("FAT32", &["mkfs.vfat", "mkfs.fat"], "dosfstools"),
        ("exFAT", &["mkfs.exfat", "mkexfatfs"], "exfatprogs"),
        ("NTFS", &["mkfs.ntfs"], "ntfs-3g"),
    ];
    let mut available = Vec::new();
    let mut missing_packages = Vec::new();
    for (label, commands, package) in format_tools {
        if has_any(commands) {
            available.push(label);
        } else {
            missing_packages.push(format!("{label} ({package})"));
        }
    }
    if missing_packages.is_empty() {
        lines.push((
            true,
            format!("rde-files: formatar discos ({})", available.join(", ")),
        ));
    } else {
        let available_text = if available.is_empty() {
            "nenhum formato disponível".to_string()
        } else {
            format!("disponíveis: {}", available.join(", "))
        };
        lines.push((
            false,
            format!(
                "rde-files: formatos de disco — {available_text}; faltam {}",
                missing_packages.join(", ")
            ),
        ));
    }

    // rde-files: arquivos compactados.
    if has("bsdtar") {
        lines.push((
            true,
            "rde-files: compactar/extrair tar*, zip e 7z (bsdtar)".to_string(),
        ));
    } else {
        let fallbacks = ["tar", "gzip", "bzip2", "xz", "zstd", "unzip", "zip"];
        let fallback_ok = fallbacks.iter().all(|tool| has(tool)) && has_any(&["7z", "7zz", "7za"]);
        if fallback_ok {
            lines.push((
                true,
                "rde-files: compactar/extrair com fallbacks tar/unzip/zip/7z (bsdtar ausente)"
                    .to_string(),
            ));
        } else {
            lines.push((
                false,
                "rde-files: instale libarchive (bsdtar, recomendado) ou os fallbacks tar, gzip, bzip2, xz, zstd, unzip, zip e p7zip"
                    .to_string(),
            ));
        }
    }

    // rde-files: AppImage.
    if Path::new("/dev/fuse").exists() && has_any(&["fusermount3", "fusermount"]) {
        lines.push((
            true,
            "rde-files: executar AppImage (/dev/fuse + fusermount)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-files: /dev/fuse ou fusermount ausente — instale fuse2/fuse3 para executar AppImage"
                .to_string(),
        ));
    }
    lines.push((
        true,
        "rde-files: mostrar ícone e instalar AppImage no Launchpad (embutido no app)".to_string(),
    ));
    if has("ffmpeg") {
        lines.push((true, "rde-files: miniaturas de vídeo (ffmpeg)".to_string()));
    } else {
        lines.push((
            false,
            "rde-files: miniaturas de vídeo opcionais — instale ffmpeg (degrada para o ícone do tipo)"
                .to_string(),
        ));
    }
    if has_any(&["pdftoppm", "gs"]) {
        lines.push((
            true,
            "rde-files: miniaturas de PDF (poppler/ghostscript)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-files: miniaturas de PDF opcionais — instale poppler ou ghostscript (degrada para o ícone do tipo)"
                .to_string(),
        ));
    }

    // rde-settings: seções de sistema.
    if has("nmcli") {
        lines.push((
            true,
            "rde-settings: Rede e Wi-Fi via NetworkManager (nmcli)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-settings: instale networkmanager para configurar rede e Wi-Fi".to_string(),
        ));
    }
    if has("bluetoothctl") {
        lines.push((
            true,
            "rde-settings: Bluetooth via BlueZ (bluetoothctl)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-settings: instale bluez e bluez-utils para configurar Bluetooth".to_string(),
        ));
    }
    if has("powerprofilesctl") {
        lines.push((
            true,
            "rde-settings: perfis de energia (powerprofilesctl)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-settings: perfis de energia opcionais — instale power-profiles-daemon".to_string(),
        ));
    }
    if has("xdg-mime") {
        lines.push((
            true,
            "rde-settings: leitura de aplicativos padrão (xdg-mime)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-settings: instale xdg-utils para ler os aplicativos padrão atuais".to_string(),
        ));
    }
    if has("chpasswd") && has("chfn") {
        lines.push((
            true,
            "rde-settings: alterar nome e senha da conta (chfn, chpasswd)".to_string(),
        ));
    } else {
        lines.push((
            false,
            "rde-settings: instale shadow para alterar nome e senha da conta".to_string(),
        ));
    }

    lines
}

fn print_dependency_report() {
    println!("Dependências de tempo de execução:");
    for (ok, message) in dependency_report(&command_exists) {
        println!("  [{}] {message}", if ok { "ok" } else { "aviso" });
    }
    println!();
    if let Some(missing) = system_missing_arch_packages() {
        if missing.is_empty() {
            println!("Pacotes oficiais do Arch Linux: todos instalados.");
        } else {
            print_missing_packages(&missing);
            println!();
            println!(
                "Instale manualmente: sudo pacman -S --needed {}",
                missing.join(" ")
            );
            println!(
                "Ou automaticamente: sudo {} --install-deps --yes",
                executable_hint()
            );
        }
        println!();
    }
    println!(
        "Nota: ferramentas ausentes afetam só o recurso correspondente (rde-files, UDisks2 ou diálogo Polkit). \
         O compositor pila/rpila e os drivers Vulkan específicos do hardware não são instalados pelo pacman do instalador."
    );
}

fn print_dependency_warnings() {
    let warnings: Vec<String> = dependency_report(&command_exists)
        .into_iter()
        .filter_map(|(ok, message)| (!ok).then_some(message))
        .collect();
    let missing_packages = system_missing_arch_packages().unwrap_or_default();
    if warnings.is_empty() && missing_packages.is_empty() {
        return;
    }
    println!();
    if !warnings.is_empty() {
        println!("Avisos de dependências de tempo de execução:");
        for warning in warnings {
            println!("  - {warning}");
        }
    }
    if !missing_packages.is_empty() {
        println!(
            "  - {} pacote(s) oficial(is) do Arch Linux ainda ausente(s); rode: sudo {} --install-deps --yes",
            missing_packages.len(),
            executable_hint()
        );
    }
}

fn print_success(paths: &InstallPaths, greeter: bool, dry_run: bool) {
    println!();
    if dry_run {
        println!("Plano seco concluído. Nada foi alterado.");
        return;
    }
    println!("RocketDesktop instalado em {}.", paths.prefix.display());
    println!();
    println!("Próximos passos:");
    println!(
        "  1. Inicie a sessão com: {}/{}",
        paths.bin.display(),
        SESSION_SCRIPT
    );
    println!("     (ou selecione RocketDesktop no gerenciador de login)");
    if greeter {
        println!(
            "  2. Greeter configurado automaticamente no greetd; faça logout ou reinicie para usar a nova tela de login."
        );
    } else if paths.mode == Mode::User {
        println!(
            "  2. Modo --user: o greetd do sistema não foi alterado (instale como root para configurar /etc/greetd)."
        );
    } else {
        println!(
            "  2. greetd não configurado automaticamente (verifique se greetd, pila e o usuário 'greeter' estão instalados)."
        );
    }
    println!(
        "  3. Os atalhos e a sessão foram apontados para os binários em {};",
        paths.bin.display()
    );
    println!("     não dependem do PATH da sessão.");
    println!(
        "  4. Opcional: teste o diálogo Polkit com {}/rde-polkit-agent --check",
        paths.bin.display()
    );
    println!("  5. Os apps usam ~/.config/rocket/<app>/config.ron.");
    println!("  6. Para remover: {}", uninstall_hint(paths));
}

fn uninstall_hint(paths: &InstallPaths) -> String {
    match paths.mode {
        Mode::User => format!("{} --user --uninstall", executable_hint()),
        Mode::SystemDefault => format!("sudo {} --uninstall", executable_hint()),
        Mode::Custom => format!(
            "{} --prefix {} --uninstall",
            executable_hint(),
            paths.prefix.display()
        ),
    }
}

fn executable_hint() -> &'static str {
    "target/release/install-rde"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_cli() -> Cli {
        Cli {
            user: false,
            prefix: None,
            source: None,
            bin_dir: None,
            dry_run: false,
            yes: true,
            uninstall: false,
            no_desktop: false,
            check_deps: false,
            install_deps: false,
            reinstall: false,
            skip_deps: false,
        }
    }

    #[test]
    fn resolves_paths_for_each_mode() {
        let system = InstallPaths::resolve_with(&base_cli(), None, None).unwrap();
        assert_eq!(system.mode, Mode::SystemDefault);
        assert_eq!(system.bin, PathBuf::from("/usr/local/bin"));
        assert_eq!(
            system.applications,
            PathBuf::from("/usr/local/share/applications")
        );
        assert_eq!(
            system.wayland_sessions,
            PathBuf::from("/usr/share/wayland-sessions")
        );

        let mut custom_cli = base_cli();
        custom_cli.prefix = Some(PathBuf::from("/opt/rde"));
        let custom = InstallPaths::resolve_with(&custom_cli, None, None).unwrap();
        assert_eq!(custom.mode, Mode::Custom);
        assert_eq!(custom.bin, PathBuf::from("/opt/rde/bin"));
        assert_eq!(
            custom.applications,
            PathBuf::from("/opt/rde/share/applications")
        );
        assert_eq!(
            custom.wayland_sessions,
            PathBuf::from("/opt/rde/share/wayland-sessions")
        );

        let mut user_cli = base_cli();
        user_cli.user = true;
        let home = PathBuf::from("/home/ana");
        let data = PathBuf::from("/home/ana/.local/share");
        let user =
            InstallPaths::resolve_with(&user_cli, Some(home.clone()), Some(data.clone())).unwrap();
        assert_eq!(user.mode, Mode::User);
        assert_eq!(user.prefix, home.join(".local"));
        assert_eq!(user.bin, home.join(".local/bin"));
        assert_eq!(user.applications, data.join("applications"));
        assert_eq!(user.wayland_sessions, data.join("wayland-sessions"));
    }

    #[test]
    fn user_mode_respects_xdg_data_home() {
        let mut cli = base_cli();
        cli.user = true;
        let home = PathBuf::from("/home/ana");
        let data = PathBuf::from("/tmp/xdg-data-custom");
        let paths = InstallPaths::resolve_with(&cli, Some(home), Some(data.clone())).unwrap();
        assert_eq!(paths.applications, data.join("applications"));
        assert_eq!(paths.wayland_sessions, data.join("wayland-sessions"));
    }

    #[test]
    fn builds_plan_for_binaries_session_and_desktops() {
        let repo = tempfile::tempdir().unwrap();
        let extra_desktop = repo.path().join("extra/desktop");
        fs::create_dir_all(&extra_desktop).unwrap();
        fs::write(repo.path().join("extra/rde-session"), "#!/bin/sh\n").unwrap();
        fs::write(
            extra_desktop.join("rde.desktop"),
            "[Desktop Entry]\nExec=rde-session\nType=Application\n",
        )
        .unwrap();
        fs::write(
            extra_desktop.join("rde-settings.desktop"),
            "[Desktop Entry]\nExec=rde-settings\nType=Application\n",
        )
        .unwrap();
        fs::write(
            extra_desktop.join("rde-files.desktop"),
            "[Desktop Entry]\nExec=rde-files %U\nType=Application\n",
        )
        .unwrap();
        fs::write(
            extra_desktop.join("rde-terminal.desktop"),
            "[Desktop Entry]\nExec=rde-terminal\nType=Application\n",
        )
        .unwrap();
        fs::write(
            extra_desktop.join("rde-editor.desktop"),
            "[Desktop Entry]\nExec=rde-editor\nType=Application\n",
        )
        .unwrap();
        let bin_dir = tempfile::tempdir().unwrap();
        for name in [
            "rde",
            "rde-settings",
            "rde-files",
            "rde-terminal",
            "rde-editor",
            "rde-polkit-agent",
        ] {
            fs::write(bin_dir.path().join(name), "bin").unwrap();
        }
        let paths = InstallPaths {
            prefix: PathBuf::from("/opt/rde"),
            bin: PathBuf::from("/opt/rde/bin"),
            applications: PathBuf::from("/opt/rde/share/applications"),
            wayland_sessions: PathBuf::from("/opt/rde/share/wayland-sessions"),
            mode: Mode::Custom,
        };
        let actions = build_plan(repo.path(), bin_dir.path(), &paths, false, false).unwrap();
        let dests: Vec<PathBuf> = actions.iter().map(|action| action.dest.clone()).collect();
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-shell")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-settings")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-files")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-polkit-agent")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-terminal")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-editor")));
        assert!(!dests.contains(&PathBuf::from("/opt/rde/bin/rde-greeter")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-session")));
        assert!(dests.contains(&PathBuf::from(
            "/opt/rde/share/wayland-sessions/rde.desktop"
        )));
        assert!(dests.contains(&PathBuf::from(
            "/opt/rde/share/applications/rde-settings.desktop"
        )));
        assert!(dests.contains(&PathBuf::from(
            "/opt/rde/share/applications/rde-files.desktop"
        )));
        assert!(dests.contains(&PathBuf::from(
            "/opt/rde/share/applications/rde-terminal.desktop"
        )));
        assert!(dests.contains(&PathBuf::from(
            "/opt/rde/share/applications/rde-editor.desktop"
        )));

        let action_content = |dest: &str| {
            actions
                .iter()
                .find(|action| action.dest == Path::new(dest))
                .and_then(|action| action.contents.as_deref())
                .unwrap()
        };
        assert!(
            action_content("/opt/rde/bin/rde")
                .contains("exec /opt/rde/bin/rde-shell --layershell")
        );
        assert!(
            action_content("/opt/rde/share/wayland-sessions/rde.desktop")
                .contains("Exec=\"/opt/rde/bin/rde-session\"")
        );
        assert!(
            action_content("/opt/rde/share/applications/rde-files.desktop")
                .contains("Exec=\"/opt/rde/bin/rde-files\" %U")
        );
        assert!(
            action_content("/opt/rde/share/applications/rde-settings.desktop")
                .contains("Exec=\"/opt/rde/bin/rde-settings\"")
        );
        assert!(
            action_content("/opt/rde/share/applications/rde-terminal.desktop")
                .contains("Exec=\"/opt/rde/bin/rde-terminal\"")
        );
        assert!(
            action_content("/opt/rde/share/applications/rde-editor.desktop")
                .contains("Exec=\"/opt/rde/bin/rde-editor\"")
        );

        let no_desktop = build_plan(repo.path(), bin_dir.path(), &paths, true, false).unwrap();
        let dests: Vec<PathBuf> = no_desktop
            .iter()
            .map(|action| action.dest.clone())
            .collect();
        assert!(!dests.contains(&PathBuf::from("/opt/rde/bin/rde-session")));
        assert!(!dests.contains(&PathBuf::from(
            "/opt/rde/share/applications/rde-files.desktop"
        )));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-files")));
        assert!(dests.contains(&PathBuf::from("/opt/rde/bin/rde-polkit-agent")));

        // Com rde-greeter presente e --greeter (dry_run), inclui sessão,
        // config do compositor e /etc/greetd/config.toml.
        fs::create_dir_all(repo.path().join("extra/greetd")).unwrap();
        fs::write(
            repo.path().join("extra/greetd/rde-greeter-session"),
            "#!/bin/sh\n",
        )
        .unwrap();
        fs::write(
            repo.path().join("extra/greetd/rde-greeter.toml"),
            "default-bindings = false\n",
        )
        .unwrap();
        fs::write(bin_dir.path().join("rde-greeter"), "bin").unwrap();

        let greeter_plan = build_plan(repo.path(), bin_dir.path(), &paths, false, true).unwrap();
        let greeter_dests: Vec<PathBuf> = greeter_plan.iter().map(|a| a.dest.clone()).collect();
        assert!(greeter_dests.contains(&PathBuf::from("/opt/rde/bin/rde-greeter")));
        assert!(greeter_dests.contains(&PathBuf::from("/opt/rde/bin/rde-greeter-session")));
        assert!(greeter_dests.contains(&PathBuf::from("/etc/greetd/rde-greeter.toml")));
        assert!(greeter_dests.contains(&PathBuf::from("/etc/greetd/config.toml")));
        assert!(
            greeter_dests.contains(&PathBuf::from("/etc/polkit-1/rules.d/49-rde-greeter.rules"))
        );
        let greetd_cfg = greeter_plan
            .iter()
            .find(|a| a.dest == Path::new("/etc/greetd/config.toml"))
            .and_then(|a| a.contents.as_deref())
            .unwrap();
        assert!(greetd_cfg.contains("/opt/rde/bin/rde-greeter-session"));
        assert!(greetd_cfg.contains("user = \"greeter\""));
    }

    #[test]
    fn desktop_assets_exist_for_all_installed_apps() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (binary, desktop) in APP_DESKTOPS {
            assert!(
                OPTIONAL_BINS.contains(binary),
                "{binary} tem .desktop mas não está em OPTIONAL_BINS"
            );
            let path = repo.join("extra/desktop").join(desktop);
            assert!(path.is_file(), "faltou o arquivo {}", path.display());
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                text.contains(&format!("Exec={binary}")),
                "{} não aponta para {binary}",
                path.display()
            );
            assert!(
                text.contains("Type=Application"),
                "{} não é Type=Application",
                path.display()
            );
        }
    }

    #[test]
    fn quotes_desktop_exec_paths() {
        assert_eq!(
            desktop_quote("/opt/rde/bin/rde-files"),
            "\"/opt/rde/bin/rde-files\""
        );
        assert_eq!(desktop_quote("/opt/My Apps/rde"), "\"/opt/My Apps/rde\"");
        assert_eq!(desktop_quote("/opt/100%/rde"), "\"/opt/100%%/rde\"");
        assert_eq!(desktop_quote("/opt/a\"b/rde"), "\"/opt/a\\\"b/rde\"");
    }

    #[test]
    fn install_replaces_files_atomically_and_writes_generated_content() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src-bin");
        fs::write(&src, b"novo").unwrap();
        let dest = root.path().join("bin").join("rde");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(&dest, b"antigo").unwrap();
        let desktop = root.path().join("apps/rde-files.desktop");
        let paths = InstallPaths {
            prefix: root.path().to_path_buf(),
            bin: root.path().join("bin"),
            applications: root.path().join("apps"),
            wayland_sessions: root.path().join("sessions"),
            mode: Mode::Custom,
        };
        let actions = vec![
            Action {
                src: src.clone(),
                dest: dest.clone(),
                mode: 0o755,
                kind: "binário",
                contents: None,
                owner: None,
            },
            Action {
                src: root.path().join("orig.desktop"),
                dest: desktop.clone(),
                mode: 0o644,
                kind: "atalho de aplicativo",
                contents: Some("[Desktop Entry]\nExec=\"/x/rde-files\" %U\n".to_string()),
                owner: None,
            },
        ];
        install(&actions, &paths, false).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"novo");
        assert_eq!(
            fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            fs::read_to_string(&desktop).unwrap(),
            "[Desktop Entry]\nExec=\"/x/rde-files\" %U\n"
        );
        assert_eq!(
            fs::metadata(&desktop).unwrap().permissions().mode() & 0o777,
            0o644
        );
        let left_over: Vec<_> = fs::read_dir(root.path().join("bin"))
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".rde-tmp-"))
            .collect();
        assert!(left_over.is_empty());
    }

    #[test]
    fn pila_launcher_command_quotes_paths_and_subcommand() {
        assert_eq!(
            pila_launcher_command(Path::new("/usr/local/bin/rde")),
            "/usr/local/bin/rde toggle-launcher"
        );
        assert_eq!(
            pila_launcher_command(Path::new("/home/ana/My Apps/rde")),
            "'/home/ana/My Apps/rde' toggle-launcher"
        );
    }

    #[test]
    fn pila_config_replaces_launcher_preserving_format_and_is_idempotent() {
        let original = r#"# config do Pila
mod = "super"
launcher = "fuzzel" # launcher padrão

[bindings]
"Mod+D" = "launcher"
"#;
        let command = "/opt/rde/bin/rde toggle-launcher";
        let updated = apply_pila_launcher(original, command).unwrap();
        assert!(
            updated.contains("launcher = \"/opt/rde/bin/rde toggle-launcher\" # launcher padrão")
        );
        assert!(updated.contains("# config do Pila"));
        assert!(updated.contains("[bindings]"));
        assert!(updated.contains("\"Mod+D\" = \"launcher\""));
        let parsed: toml::Table = updated.parse().unwrap();
        assert_eq!(
            parsed.get("launcher").and_then(toml::Value::as_str),
            Some(command)
        );
        // Segunda execução não altera nada.
        assert!(apply_pila_launcher(&updated, command).is_none());
    }

    #[test]
    fn pila_config_inserts_launcher_before_first_table() {
        let original = "mod = \"super\"\n\n[bindings]\n\"Print\" = \"spawn grim\"\n";
        let command = "'/home/ana/My Apps/rde' toggle-launcher";
        let updated = apply_pila_launcher(original, command).unwrap();
        let launcher_at = updated.find("launcher =").unwrap();
        let table_at = updated.find("[bindings]").unwrap();
        assert!(launcher_at < table_at);
        let parsed: toml::Table = updated.parse().unwrap();
        assert_eq!(
            parsed.get("launcher").and_then(toml::Value::as_str),
            Some(command)
        );
        assert_eq!(
            parsed
                .get("bindings")
                .and_then(|value| value.get("Print"))
                .and_then(toml::Value::as_str),
            Some("spawn grim")
        );
    }

    #[test]
    fn pila_config_creates_launcher_in_empty_file() {
        let updated = apply_pila_launcher("", "/usr/bin/rde toggle-launcher").unwrap();
        assert_eq!(updated, "launcher = \"/usr/bin/rde toggle-launcher\"\n");
        let parsed: toml::Table = updated.parse().unwrap();
        assert_eq!(
            parsed.get("launcher").and_then(toml::Value::as_str),
            Some("/usr/bin/rde toggle-launcher")
        );
    }

    #[test]
    fn pila_config_action_points_to_installed_rde_bin() {
        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join(".config/pila/config.toml");
        fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        fs::write(&config_path, "mod = \"super\"\n").unwrap();
        let paths = InstallPaths {
            prefix: PathBuf::from("/opt/rde"),
            bin: PathBuf::from("/opt/rde/bin"),
            applications: PathBuf::from("/opt/rde/share/applications"),
            wayland_sessions: PathBuf::from("/opt/rde/share/wayland-sessions"),
            mode: Mode::Custom,
        };
        let action = build_pila_config_action(&paths, &config_path, Some((1000, 1000)))
            .unwrap()
            .unwrap();
        assert_eq!(action.dest, config_path);
        assert_eq!(action.owner, Some((1000, 1000)));
        let contents = action.contents.unwrap();
        assert!(contents.contains("launcher = \"/opt/rde/bin/rde toggle-launcher\""));

        // Depois de gravado, o plano fica vazio (idempotente).
        fs::write(&config_path, &contents).unwrap();
        assert!(
            build_pila_config_action(&paths, &config_path, None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn pila_config_migrates_legacy_penguin_config() {
        let original = r#"# Pila mínimo: só compositor + PenguinDE por cima.
# Sem pila-bar, sem pila-launcher, sem pila-osd, sem pila-shot.

mod = "super"

# O shell do PenguinDE é o que sobe junto com o Pila.
autostart = ["penguimde"]

# Sem launcher do Pila (o PenguinDE tem o dele).
launcher = "/usr/local/bin/rde toggle-launcher"

[bindings]
"Mod+Return"      = "terminal"
"Mod+Left"        = "snap left"
"Mod+Right"       = "snap right"
"Mod+Up"          = "snap up"
"Mod+Down"        = "snap down"
"#;
        let command = "/usr/local/bin/rde toggle-launcher";
        let updated = apply_pila_config(original, command).unwrap();
        assert!(updated.contains("autostart = []"));
        assert!(updated.contains("\"Mod+Left\"        = \"snap-toward left\""));
        assert!(updated.contains("\"Mod+Right\"       = \"snap-toward right\""));
        assert!(updated.contains("\"Mod+Up\"          = \"snap-toward up\""));
        assert!(updated.contains("\"Mod+Down\"        = \"snap-toward down\""));
        assert!(updated.contains("# Sem launcher do Pila"));
        assert!(!updated.contains("\"snap left\""));
        let parsed: toml::Table = updated.parse().unwrap();
        assert_eq!(
            parsed
                .get("autostart")
                .and_then(toml::Value::as_array)
                .map(Vec::is_empty),
            Some(true)
        );
        assert_eq!(
            parsed.get("launcher").and_then(toml::Value::as_str),
            Some(command)
        );
        assert!(apply_pila_config(&updated, command).is_none());
    }

    #[test]
    fn pila_config_migration_preserves_other_autostart_and_commands() {
        let original = r#"autostart = ["penguimde", "swaybg"]
[bindings]
"Mod+Left" = "snap left" # comentário
"Print" = "spawn echo \"snap left\""
"#;
        let updated = apply_pila_config(original, "/opt/rde/bin/rde toggle-launcher").unwrap();
        assert!(updated.contains("autostart = [\"swaybg\"]"));
        assert!(updated.contains("\"Mod+Left\" = \"snap-toward left\" # comentário"));
        assert!(updated.contains("\"Print\" = \"spawn echo \\\"snap left\\\"\""));
    }

    #[test]
    fn dependency_report_reports_ok_and_missing_tools() {
        let present = [
            "pila",
            "gio",
            "lsblk",
            "mount",
            "umount",
            "wipefs",
            "sh",
            "pkexec",
            "mkfs.ext4",
            "mkfs.btrfs",
            "bsdtar",
            "fusermount3",
        ];
        let has = |name: &str| present.contains(&name);
        let report = dependency_report(&has);
        let find = |prefix: &str| {
            report
                .iter()
                .find(|(_, line)| line.contains(prefix))
                .map(|(ok, line)| (*ok, line.clone()))
                .unwrap()
        };
        assert!(find("Sessão Wayland").0);
        assert!(find("bsdtar").0);
        let formats = find("formatos de disco");
        assert!(!formats.0);
        assert!(formats.1.contains("dosfstools"));
        assert!(formats.1.contains("disponíveis: Ext4, Btrfs"));
    }

    #[test]
    fn arch_catalog_includes_desktop_and_sshfs_dependencies() {
        let packages = arch_packages();
        for required in [
            "sshfs",
            "openssh",
            "fuse3",
            "udisks2",
            "polkit",
            "ffmpeg",
            "grim",
            "slurp",
            "networkmanager",
            "bluez",
            "pipewire-pulse",
            "xdg-utils",
            "libarchive",
        ] {
            assert!(packages.contains(&required), "faltou {required}");
        }
        let unique: HashSet<_> = packages.iter().copied().collect();
        assert_eq!(
            unique.len(),
            packages.len(),
            "catálogo tem pacotes duplicados"
        );
    }

    #[test]
    fn missing_packages_skip_installed_and_build_pacman_args() {
        let installed: HashSet<String> = ["sshfs", "openssh", "fuse3"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let missing = missing_from_installed(&installed);
        assert!(!missing.contains(&"sshfs"));
        assert!(!missing.contains(&"openssh"));
        assert!(!missing.contains(&"fuse3"));
        assert!(missing.contains(&"udisks2"));

        let args = pacman_args(&["sshfs", "openssh", "fuse3"]);
        assert_eq!(&args[..3], ["-S", "--needed", "--noconfirm"]);
        assert_eq!(&args[3..], ["sshfs", "openssh", "fuse3"]);
    }

    #[test]
    fn rust_package_satisfies_rustup_dependency() {
        let with_rust: HashSet<String> = ["rust"].into_iter().map(str::to_string).collect();
        assert!(!missing_from_installed(&with_rust).contains(&"rustup"));

        let with_rustup: HashSet<String> = ["rustup"].into_iter().map(str::to_string).collect();
        assert!(!missing_from_installed(&with_rustup).contains(&"rustup"));

        let neither = HashSet::new();
        assert!(missing_from_installed(&neither).contains(&"rustup"));
    }
}
