//! Subcomandos `rde capture ...` usados pelos atalhos globais do Pila e por
//! scripts. Não iniciam o shell nem o iced: são processos curtos (exceto
//! `record run`, o processo filho que grava até a parada cooperativa).

use rde_platform::capture::{self, ScreenshotTarget, feedback};
use rde_platform::capture_config::{CaptureConfig, HotkeysConfig, RecordingSource};
use rde_platform::hotkeys::{
    CaptureHotkeyKind, PilaBindings, install_plan, pila_config_path, plan_install,
};
use rde_platform::recording::{self, RecordingStatus, ToggleOutcome};
use std::path::PathBuf;

pub fn run(args: &[String]) -> Result<(), String> {
    let Some((command, rest)) = args.split_first() else {
        return Err(usage().to_string());
    };
    match command.as_str() {
        "screenshot" | "shot" => run_screenshot(rest),
        "record" | "recording" => run_record(rest),
        "hotkeys" => run_hotkeys(rest),
        "config" => run_config(rest),
        "--help" | "-h" | "help" => {
            println!("{}", usage());
            Ok(())
        }
        other => Err(format!("subcomando desconhecido `{other}`\n\n{}", usage())),
    }
}

fn usage() -> &'static str {
    "Uso: rde capture <comando>\n\
     \n\
     Comandos:\n\
       screenshot [--region|--window <id>]\n\
                                  Captura a tela/região/janela em ~/Pictures/screenshot_<timestamp>.webp\n\
       record toggle [--source monitor|window]\n\
                                  Inicia ou para a gravação em ~/Videos/recording_<timestamp>.webm\n\
       record start [--source monitor|window]\n\
                                  Inicia a gravação (o seletor do portal escolhe tela/região/janela)\n\
       record stop                Para a gravação\n\
       record status              Mostra o estado da gravação\n\
       record run [--source monitor|window]\n\
                                  Processo interno de gravação (chamado por toggle)\n\
       hotkeys inspect            Mostra os atalhos já mapeados no Pila e conflitos\n\
       hotkeys plan               Mostra o que seria instalado, sem alterar nada\n\
       hotkeys install [--dry-run] [--screenshot-key K] [--recording-key K] [--pila-config PATH]\n\
       config [show|init|path]    Mostra/cria ~/.config/rocket/rde/capture.ron\n\
     \n\
     Atalhos globais no Pila ficam em ~/.config/pila/config.toml ([bindings]);\n\
     captura/gravação são comandos spawn do binário rde com este subcomando.\n\
     Nenhum binding existente é sobrescrito pelo instalador."
}

fn run_screenshot(args: &[String]) -> Result<(), String> {
    let target = ScreenshotTarget::parse_args(args)?;
    match capture::take_screenshot_target(target) {
        Ok(saved) => {
            println!(
                "{}\t{}x{}\t{} bytes{}",
                saved.path.display(),
                saved.width,
                saved.height,
                saved.bytes,
                if saved.lossless {
                    " (WebP sem perdas)"
                } else {
                    " (WebP com perdas)"
                }
            );
            Ok(())
        }
        Err(err) if capture::is_cancelled(&err) => {
            println!("cancelado");
            Ok(())
        }
        Err(err) => {
            feedback("Falha na captura de tela", &err);
            Err(err)
        }
    }
}

fn parse_recording_source(args: &[String]) -> Result<Option<RecordingSource>, String> {
    let mut source = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--source" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| "--source exige monitor ou window".to_string())?;
            source =
                Some(RecordingSource::parse(value).ok_or_else(|| {
                    format!("origem desconhecida `{value}` (use monitor ou window)")
                })?);
            index += 2;
        } else if let Some(value) = arg.strip_prefix("--source=") {
            source =
                Some(RecordingSource::parse(value).ok_or_else(|| {
                    format!("origem desconhecida `{value}` (use monitor ou window)")
                })?);
            index += 1;
        } else {
            return Err(format!(
                "opção desconhecida `{arg}` (use --source monitor|window)"
            ));
        }
    }
    Ok(source)
}

fn run_record(args: &[String]) -> Result<(), String> {
    let Some((action, rest)) = args.split_first() else {
        return Err("uso: rde capture record <toggle|start|stop|status|run>".to_string());
    };
    let source = parse_recording_source(rest)?;
    let result = (|| -> Result<(), String> {
        match action.as_str() {
            "toggle" => match match source {
                Some(source) => recording::toggle_recording_with_source(source)?,
                None => recording::toggle_recording()?,
            } {
                ToggleOutcome::Started { pid } => {
                    println!("recording\tstarting\tpid={pid}");
                    Ok(())
                }
                ToggleOutcome::Stopped { path } => {
                    if let Some(path) = path {
                        println!("stopped\t{}", path.display());
                    } else {
                        println!("stopped");
                    }
                    Ok(())
                }
            },
            "start" => match match source {
                Some(source) => recording::start_recording_with_source(source)?,
                None => recording::start_recording()?,
            } {
                ToggleOutcome::Started { pid } => {
                    println!("recording\tstarting\tpid={pid}");
                    Ok(())
                }
                ToggleOutcome::Stopped { path } => {
                    if let Some(path) = path {
                        println!("stopped\t{}", path.display());
                    } else {
                        println!("stopped");
                    }
                    Ok(())
                }
            },
            "stop" => {
                match recording::stop_recording()? {
                    Some(ToggleOutcome::Stopped { path }) => {
                        if let Some(path) = path {
                            println!("stopped\t{}", path.display());
                        } else {
                            println!("stopped");
                        }
                    }
                    _ => println!("inactive"),
                }
                Ok(())
            }
            "status" => {
                print_status(recording::status());
                Ok(())
            }
            "run" => recording::run_recording_process(source.unwrap_or_default()),
            other => Err(format!(
                "ação de gravação desconhecida `{other}` (use toggle, start, stop, status ou run)"
            )),
        }
    })();
    if let Err(err) = &result {
        feedback("Falha na gravação de tela", err);
    }
    result
}

fn print_status(status: RecordingStatus) {
    if status.active {
        println!(
            "recording\tpid={}\t{}",
            status.pid.unwrap_or_default(),
            status
                .path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        );
    } else if status.starting {
        println!("starting\tpid={}", status.pid.unwrap_or_default());
    } else {
        println!("inactive");
    }
}

fn run_config(args: &[String]) -> Result<(), String> {
    let action = args.first().map(String::as_str).unwrap_or("show");
    let path = rde_platform::capture_config::path()
        .ok_or_else(|| "não foi possível resolver o diretório de configuração".to_string())?;
    match action {
        "path" => {
            println!("{}", path.display());
            Ok(())
        }
        "init" => {
            if path.exists() {
                println!("já existe: {}", path.display());
                return Ok(());
            }
            let config = CaptureConfig::default();
            config.save_to(&path)?;
            println!("criado: {}", path.display());
            Ok(())
        }
        "show" | "path?" => {
            println!("caminho: {}", path.display());
            match CaptureConfig::load_from(&path) {
                Ok(config) => {
                    let text =
                        ron::ser::to_string_pretty(&config, ron::ser::PrettyConfig::default())
                            .map_err(|err| format!("falha ao serializar configuração: {err}"))?;
                    println!("{text}");
                    Ok(())
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    println!("(ausente; usando padrões)");
                    Ok(())
                }
                Err(err) => Err(format!("configuração inválida: {err}")),
            }
        }
        "edit" => {
            println!(
                "Edite {} (ex.: `rde capture config init` para criar o padrão).",
                path.display()
            );
            Ok(())
        }
        other => Err(format!(
            "ação de config desconhecida `{other}` (use show, init ou path)"
        )),
    }
}

fn run_hotkeys(args: &[String]) -> Result<(), String> {
    let Some((action, rest)) = args.split_first() else {
        return Err("uso: rde capture hotkeys <inspect|plan|install> [opções]".to_string());
    };
    let mut pila_config: Option<PathBuf> = None;
    let mut screenshot_key: Option<String> = None;
    let mut recording_key: Option<String> = None;
    let mut dry_run = false;
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--dry-run" => {
                dry_run = true;
                index += 1;
            }
            "--pila-config" => {
                let value = rest
                    .get(index + 1)
                    .ok_or_else(|| "--pila-config exige um caminho".to_string())?;
                pila_config = Some(PathBuf::from(value));
                index += 2;
            }
            "--screenshot-key" => {
                let value = rest
                    .get(index + 1)
                    .ok_or_else(|| "--screenshot-key exige uma tecla".to_string())?;
                screenshot_key = Some(value.clone());
                index += 2;
            }
            "--recording-key" => {
                let value = rest
                    .get(index + 1)
                    .ok_or_else(|| "--recording-key exige uma tecla".to_string())?;
                recording_key = Some(value.clone());
                index += 2;
            }
            other => {
                return Err(format!(
                    "opção desconhecida `{other}` (use --dry-run, --screenshot-key, --recording-key ou --pila-config)"
                ));
            }
        }
    }

    let config_path = pila_config.clone().unwrap_or_else(pila_config_path);
    let bindings = PilaBindings::load_from(&config_path)?;
    let config = CaptureConfig::load();
    let mut hotkeys = HotkeysConfig {
        screenshot: config.hotkeys.screenshot,
        recording: config.hotkeys.recording,
    };
    if let Some(key) = screenshot_key {
        hotkeys.screenshot = key;
    }
    if let Some(key) = recording_key {
        hotkeys.recording = key;
    }
    let exe = std::env::current_exe()
        .map_err(|err| format!("não foi possível obter o caminho do executável rde: {err}"))?;

    match action.as_str() {
        "inspect" => {
            print_inspect(&bindings, &hotkeys, &exe);
            Ok(())
        }
        "plan" => {
            let plan = plan_install(&bindings, &hotkeys, &exe);
            print_plan(&plan);
            if plan.conflicts.is_empty() {
                Ok(())
            } else {
                Err("há conflitos de tecla; escolha outra combinação".to_string())
            }
        }
        "install" => {
            let plan = install_plan(&bindings, &hotkeys, &exe, dry_run)?;
            print_plan(&plan);
            if plan.has_changes() {
                if dry_run {
                    println!("(dry-run: nada foi gravado)");
                } else {
                    println!(
                        "atalhos gravados em {}; o Pila recarrega o config.toml ao salvar.",
                        bindings.path.display()
                    );
                    println!(
                        "valide com: pila --check-config --config {}",
                        bindings.path.display()
                    );
                }
            } else {
                println!("nada a fazer: atalhos já estão instalados.");
            }
            Ok(())
        }
        other => Err(format!(
            "ação de hotkeys desconhecida `{other}` (use inspect, plan ou install)"
        )),
    }
}

fn print_inspect(bindings: &PilaBindings, hotkeys: &HotkeysConfig, exe: &std::path::Path) {
    println!("config Pila: {}", bindings.path.display());
    println!(
        "mod = {:?}, default-bindings = {}",
        bindings.mod_key, bindings.default_bindings
    );
    println!(
        "bindings no arquivo do usuário: {}",
        bindings.bindings.len()
    );
    for binding in &bindings.bindings {
        let mut flags = String::new();
        if binding.repeat {
            flags.push_str(" repeat");
        }
        if binding.allow_when_locked {
            flags.push_str(" allow-when-locked");
        }
        println!("  {:24} = {}{}", binding.key, binding.action, flags);
    }
    println!(
        "teclas ocupadas (incluindo padrões): {}",
        bindings.occupied.len()
    );
    println!(
        "captura desejada: {:?} -> {}",
        hotkeys.screenshot,
        rde_platform::hotkeys::binding_action(CaptureHotkeyKind::Screenshot, exe)
    );
    println!(
        "gravação desejada: {:?} -> {}",
        hotkeys.recording,
        rde_platform::hotkeys::binding_action(CaptureHotkeyKind::Recording, exe)
    );
    let plan = plan_install(bindings, hotkeys, exe);
    if plan.conflicts.is_empty() {
        println!(
            "status: sem conflitos ({})",
            if plan.has_changes() {
                "pronto para instalar"
            } else {
                "já instalado"
            }
        );
    } else {
        println!("status: conflitos encontrados:");
        for conflict in &plan.conflicts {
            let kind = match conflict.kind {
                CaptureHotkeyKind::Screenshot => "captura",
                CaptureHotkeyKind::Recording => "gravação",
            };
            println!(
                "  - {kind} `{}` ocupada por: {}",
                conflict.key, conflict.occupied_by
            );
        }
    }
}

fn print_plan(plan: &rde_platform::hotkeys::HotkeyPlan) {
    println!("config Pila: {}", plan.config_path.display());
    for addition in &plan.additions {
        let kind = match addition.kind {
            CaptureHotkeyKind::Screenshot => "captura",
            CaptureHotkeyKind::Recording => "gravação",
        };
        if addition.already_installed {
            println!(
                "  {kind}: {:?} já instalado -> {}",
                addition.key, addition.action
            );
        } else {
            println!("  {kind}: {:?} = {:?}", addition.key, addition.action);
        }
    }
    for conflict in &plan.conflicts {
        let kind = match conflict.kind {
            CaptureHotkeyKind::Screenshot => "captura",
            CaptureHotkeyKind::Recording => "gravação",
        };
        println!(
            "  CONFLITO {kind}: {:?} já ocupada por {}",
            conflict.key, conflict.occupied_by
        );
    }
}
