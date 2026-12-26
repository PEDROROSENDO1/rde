//! AutoClick em Wayland via ponteiro virtual (`/dev/uinput`).
//!
//! O compositor não expõe um protocolo de injeção de ponteiro compatível com
//! todos os ambientes (o Pila, por exemplo, não implementa
//! `zwlr_virtual_pointer_manager_v1`). Um dispositivo virtual criado pelo
//! kernel via `uinput` aparece para o compositor como um mouse físico comum,
//! então funciona em Wayland sem depender do compositor.
//!
//! O dispositivo declara eixos absolutos (`ABS_X`/`ABS_Y`), o que permite
//! posicionar o ponteiro em coordenadas da tela antes de clicar. No modo
//! contínuo o ponteiro permanece onde estiver e apenas os botões são emitidos;
//! no modo script o worker executa a sequência interpretada por
//! `rde_core::parse_script` (`move`, `click`, `wait`, `repeat`).
//!
//! O worker roda em uma thread própria e nunca bloqueia a UI: o shell envia
//! comandos por canal e consulta o estado compartilhado (`AutoClickStatus`).

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, EventType, InputEvent, KeyCode, PropType,
    UinputAbsSetup,
};
use rde_core::{
    AutoClickButton, AutoClickKey, AutoClickMode, AutoClickScript, ScriptStep,
    format_script_duration, parse_script,
};
use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Atraso entre iniciar e o primeiro clique.
///
/// O botão "Iniciar" fica sob o ponteiro; o atraso dá tempo de mover o cursor
/// até o alvo (ou de conferir o script) antes que o primeiro clique virtual
/// aconteça.
pub const START_DELAY: Duration = Duration::from_millis(2_000);
pub const MAX_START_DELAY_SECS: u32 = 86_400;

/// Intervalo entre cliques de um mesmo ciclo (simples/duplo/triplo).
const MULTI_CLICK_GAP: Duration = Duration::from_millis(35);
/// Tempo que o botão fica pressionado em cada clique de script.
const SCRIPT_CLICK_HOLD: Duration = Duration::from_millis(35);
/// Pausa curta depois de mover o ponteiro, para o compositor entregar o
/// movimento antes do clique seguinte.
const MOVE_SETTLE: Duration = Duration::from_millis(20);

/// Faixa usada nos eixos absolutos do dispositivo virtual. O libinput mapeia
/// essa faixa para o tamanho do output antes de entregar o evento.
const ABS_MAX: i32 = 32_767;
const ABS_RANGE: u64 = 32_768;

/// Estado observável do AutoClick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoClickPhase {
    Stopped,
    Countdown,
    Running,
}

impl AutoClickPhase {
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Stopped)
    }
}

/// Snapshot passivo para a UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoClickStatus {
    pub phase: AutoClickPhase,
    pub clicks: u64,
    /// Tempo restante da contagem regressiva inicial, em milissegundos.
    pub countdown_ms: u32,
    pub limit_reached: bool,
    /// O script chegou ao fim naturalmente.
    pub completed: bool,
    /// Comando atual do script, quando estiver executando um.
    pub step: Option<String>,
    pub error: Option<String>,
}

impl Default for AutoClickStatus {
    fn default() -> Self {
        Self {
            phase: AutoClickPhase::Stopped,
            clicks: 0,
            countdown_ms: 0,
            limit_reached: false,
            completed: false,
            step: None,
            error: None,
        }
    }
}

/// Preferências efetivas passadas ao worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoClickSettings {
    pub mode: AutoClickMode,
    pub interval_ms: u32,
    pub jitter_ms: u32,
    pub button: AutoClickButton,
    pub clicks_per_cycle: u8,
    pub start_delay_secs: u32,
    pub click_limit: u32,
    /// Texto do script (usado apenas no modo [`AutoClickMode::Script`]).
    pub script: String,
    /// Tamanho lógico do monitor focado, usado para converter coordenadas do
    /// script em valores absolutos do dispositivo virtual.
    pub screen_width: u32,
    pub screen_height: u32,
}

impl Default for AutoClickSettings {
    fn default() -> Self {
        Self {
            mode: AutoClickMode::Continuous,
            interval_ms: 100,
            jitter_ms: 0,
            button: AutoClickButton::Left,
            clicks_per_cycle: 1,
            start_delay_secs: 2,
            click_limit: 1,
            script: String::new(),
            screen_width: 1920,
            screen_height: 1080,
        }
    }
}

impl AutoClickSettings {
    pub fn sanitized(mut self) -> Self {
        self.interval_ms = self.interval_ms.clamp(10, 2_000);
        self.jitter_ms = self
            .jitter_ms
            .min(200)
            .min(self.interval_ms.saturating_sub(1));
        self.clicks_per_cycle = self.clicks_per_cycle.clamp(1, 3);
        self.start_delay_secs = self.start_delay_secs.min(MAX_START_DELAY_SECS);
        self.click_limit = self.click_limit.min(1_000_000);
        self.screen_width = self.screen_width.clamp(1, 100_000);
        self.screen_height = self.screen_height.clamp(1, 100_000);
        self
    }

    pub fn start_delay(&self) -> Duration {
        Duration::from_secs(u64::from(self.start_delay_secs))
    }

    /// Intervalo do próximo ciclo, com jitter opcional.
    pub fn delay_ms(&self, rng: &mut JitterRng) -> u64 {
        let base = i64::from(self.interval_ms);
        let jitter = if self.jitter_ms == 0 {
            0
        } else {
            let span = i64::from(self.jitter_ms) * 2 + 1;
            (rng.next() % span as u64) as i64 - i64::from(self.jitter_ms)
        };
        (base + jitter).max(1) as u64
    }
}

/// Gerador xorshift simples para o jitter (sem dependência extra).
#[derive(Debug, Clone, Copy)]
pub struct JitterRng(u64);

impl JitterRng {
    pub fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let seed = nanos ^ (u64::from(std::process::id()) << 32);
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    pub fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }
}

impl Default for JitterRng {
    fn default() -> Self {
        Self::new()
    }
}

enum Command {
    Start(AutoClickSettings),
    Update(AutoClickSettings),
    Stop,
    ResetCounter,
    Shutdown,
}

#[derive(Debug)]
struct Shared {
    phase: AutoClickPhase,
    clicks: u64,
    countdown_until: Option<Instant>,
    limit_reached: bool,
    completed: bool,
    step: Option<String>,
    error: Option<String>,
}

/// Handle do AutoClick; mantém o worker vivo e envia comandos sem bloquear.
pub struct AutoClick {
    tx: Sender<Command>,
    shared: Arc<Mutex<Shared>>,
    join: Option<JoinHandle<()>>,
}

impl AutoClick {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared {
            phase: AutoClickPhase::Stopped,
            clicks: 0,
            countdown_until: None,
            limit_reached: false,
            completed: false,
            step: None,
            error: None,
        }));
        let worker_shared = Arc::clone(&shared);

        let join = match thread::Builder::new()
            .name("rde-autoclick".to_string())
            .spawn(move || Worker::new(worker_shared).run(rx))
        {
            Ok(join) => Some(join),
            Err(err) => {
                publish_to(&shared, |state| {
                    state.error = Some(format!(
                        "Não foi possível iniciar o worker do AutoClick: {err}"
                    ));
                });
                None
            }
        };

        Self { tx, shared, join }
    }

    pub fn status(&self) -> AutoClickStatus {
        let shared = self.shared.lock().unwrap_or_else(|err| err.into_inner());
        let countdown_ms = if shared.phase == AutoClickPhase::Countdown {
            shared
                .countdown_until
                .map(|until| {
                    until
                        .saturating_duration_since(Instant::now())
                        .as_millis()
                        .min(u128::from(u32::MAX)) as u32
                })
                .unwrap_or(0)
        } else {
            0
        };
        AutoClickStatus {
            phase: shared.phase,
            clicks: shared.clicks,
            countdown_ms,
            limit_reached: shared.limit_reached,
            completed: shared.completed,
            step: shared.step.clone(),
            error: shared.error.clone(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .phase
            .is_active()
    }

    pub fn start(&self, settings: AutoClickSettings) {
        let settings = settings.sanitized();

        // Valida o script antes do estado otimista para mostrar o erro na hora,
        // sem piscar a contagem regressiva.
        if settings.mode == AutoClickMode::Script
            && let Err(err) = parse_script(&settings.script)
        {
            if self.is_active() {
                let _ = self.tx.send(Command::Stop);
            }
            publish_to(&self.shared, |state| {
                state.phase = AutoClickPhase::Stopped;
                state.clicks = 0;
                state.countdown_until = None;
                state.limit_reached = false;
                state.completed = false;
                state.step = None;
                state.error = Some(err.to_string());
            });
            return;
        }

        let delay = settings.start_delay();
        let (phase, countdown_until) = if delay.is_zero() {
            (AutoClickPhase::Running, None)
        } else {
            (AutoClickPhase::Countdown, Some(Instant::now() + delay))
        };
        // Estado otimista: a UI já mostra a contagem regressiva e agenda os
        // ticks; se o worker falhar ao abrir `/dev/uinput`, ele publica o erro
        // e volta para `Stopped` no próximo comando.
        publish_to(&self.shared, |state| {
            state.phase = phase;
            state.clicks = 0;
            state.countdown_until = countdown_until;
            state.limit_reached = false;
            state.completed = false;
            state.step = None;
            state.error = None;
        });
        let _ = self.tx.send(Command::Start(settings));
    }

    pub fn update(&self, settings: AutoClickSettings) {
        let _ = self.tx.send(Command::Update(settings.sanitized()));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Command::Stop);
    }

    pub fn reset_counter(&self) {
        let _ = self.tx.send(Command::ResetCounter);
    }
}

impl Default for AutoClick {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AutoClick {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn publish_to(shared: &Arc<Mutex<Shared>>, update: impl FnOnce(&mut Shared)) {
    let mut state = shared.lock().unwrap_or_else(|err| err.into_inner());
    update(&mut state);
}

/// Instrução já expandida (blocos `repeat` resolvidos) para o worker.
#[derive(Debug, Clone)]
enum RuntimeOp {
    Move {
        x: u32,
        y: u32,
    },
    Click {
        button: AutoClickButton,
        count: u8,
    },
    Key {
        modifiers: Vec<AutoClickKey>,
        key: AutoClickKey,
        count: u8,
    },
    Wait {
        ms: u64,
    },
}

impl RuntimeOp {
    fn label(&self) -> String {
        match self {
            Self::Move { x, y } => format!("Mover para ({x}, {y})"),
            Self::Click { button, count } => {
                let button = button.label().to_lowercase();
                if *count > 1 {
                    format!("Clicar {count}× ({button})")
                } else {
                    format!("Clicar ({button})")
                }
            }
            Self::Key {
                modifiers,
                key,
                count,
            } => {
                let mut parts: Vec<&str> = modifiers.iter().map(|m| m.label()).collect();
                parts.push(key.label());
                let combo = parts.join("+");
                if *count > 1 {
                    format!("Tecla {combo} ({count}×)")
                } else {
                    format!("Tecla {combo}")
                }
            }
            Self::Wait { ms } => format!("Aguardar {}", format_script_duration(*ms)),
        }
    }
}

enum PendingOp {
    Click {
        button: AutoClickButton,
        remaining: u8,
    },
    Key {
        modifiers: Vec<AutoClickKey>,
        key: AutoClickKey,
        remaining: u8,
    },
    Wait,
}

fn flatten_script(script: &AutoClickScript, default_button: AutoClickButton) -> Vec<RuntimeOp> {
    fn push_steps(steps: &[ScriptStep], default_button: AutoClickButton, out: &mut Vec<RuntimeOp>) {
        for step in steps {
            match step {
                ScriptStep::Move { x, y } => out.push(RuntimeOp::Move { x: *x, y: *y }),
                ScriptStep::Click { button, count } => out.push(RuntimeOp::Click {
                    button: button.unwrap_or(default_button),
                    count: *count,
                }),
                ScriptStep::Key {
                    modifiers,
                    key,
                    count,
                } => out.push(RuntimeOp::Key {
                    modifiers: modifiers.clone(),
                    key: *key,
                    count: *count,
                }),
                ScriptStep::Wait { ms } => out.push(RuntimeOp::Wait { ms: *ms }),
                ScriptStep::Repeat { count, body } => {
                    for _ in 0..*count {
                        push_steps(body, default_button, out);
                    }
                }
            }
        }
    }

    let mut ops = Vec::new();
    push_steps(&script.steps, default_button, &mut ops);
    ops
}

struct Worker {
    shared: Arc<Mutex<Shared>>,
    device: Option<VirtualDevice>,
    keyboard: Option<VirtualDevice>,
    settings: AutoClickSettings,
    clicks: u64,
    phase: AutoClickPhase,
    countdown_until: Option<Instant>,
    next_at: Option<Instant>,
    rng: JitterRng,
    program: Vec<RuntimeOp>,
    pc: usize,
    pending: Option<PendingOp>,
    step: Option<String>,
    completed: bool,
}

impl Worker {
    fn new(shared: Arc<Mutex<Shared>>) -> Self {
        Self {
            shared,
            device: None,
            keyboard: None,
            settings: AutoClickSettings::default(),
            clicks: 0,
            phase: AutoClickPhase::Stopped,
            countdown_until: None,
            next_at: None,
            rng: JitterRng::new(),
            program: Vec::new(),
            pc: 0,
            pending: None,
            step: None,
            completed: false,
        }
    }

    fn publish(&self, update: impl FnOnce(&mut Shared)) {
        publish_to(&self.shared, update);
    }

    fn run(mut self, rx: Receiver<Command>) {
        loop {
            match self.phase {
                AutoClickPhase::Stopped => match rx.recv() {
                    Ok(command) => {
                        if !self.handle_command(command) {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                AutoClickPhase::Countdown => {
                    let Some(until) = self.countdown_until else {
                        self.phase = AutoClickPhase::Stopped;
                        continue;
                    };
                    let now = Instant::now();
                    if now >= until {
                        self.enter_running();
                        continue;
                    }
                    match rx.recv_timeout(until.saturating_duration_since(now)) {
                        Ok(command) => {
                            if !self.handle_command(command) {
                                break;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => self.enter_running(),
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
                AutoClickPhase::Running => {
                    let due = self.next_at.unwrap_or_else(Instant::now);
                    let now = Instant::now();
                    if now < due {
                        match rx.recv_timeout(due.saturating_duration_since(now)) {
                            Ok(command) => {
                                if !self.handle_command(command) {
                                    break;
                                }
                                continue;
                            }
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }

                    match self.settings.mode {
                        AutoClickMode::Continuous => self.continuous_tick(),
                        AutoClickMode::Script => self.script_tick(),
                    }
                }
            }
        }
        self.release_device();
    }

    fn handle_command(&mut self, command: Command) -> bool {
        match command {
            Command::Start(settings) => self.start(settings),
            Command::Update(settings) => {
                let sanitized = settings.sanitized();
                if self.phase != AutoClickPhase::Stopped && sanitized.mode != self.settings.mode {
                    // Trocar de modo com o worker ativo não pode misturar o
                    // laço contínuo com um programa de script incompatível:
                    // para de forma limpa e deixa o shell decidir reiniciar.
                    return self.handle_command(Command::Stop);
                }
                if self.settings.mode == AutoClickMode::Script
                    && self.phase != AutoClickPhase::Stopped
                {
                    // O programa em execução é um snapshot do script iniciado;
                    // editar o texto no painel só vale para a próxima execução.
                    // Limite e tamanho da tela continuam valendo na hora.
                    self.settings.click_limit = sanitized.click_limit;
                    self.settings.screen_width = sanitized.screen_width;
                    self.settings.screen_height = sanitized.screen_height;
                } else {
                    self.settings = sanitized;
                }
            }
            Command::Stop => {
                self.phase = AutoClickPhase::Stopped;
                self.countdown_until = None;
                self.next_at = None;
                self.pending = None;
                self.program.clear();
                self.pc = 0;
                self.step = None;
                self.completed = false;
                self.release_device();
                self.publish(|state| {
                    state.phase = AutoClickPhase::Stopped;
                    state.countdown_until = None;
                    state.limit_reached = false;
                    state.completed = false;
                    state.step = None;
                });
            }
            Command::ResetCounter => {
                self.clicks = 0;
                let stopped = self.phase == AutoClickPhase::Stopped;
                if stopped {
                    self.completed = false;
                    self.step = None;
                }
                self.publish(|state| {
                    state.clicks = 0;
                    state.limit_reached = false;
                    if stopped {
                        state.completed = false;
                        state.step = None;
                    }
                });
            }
            Command::Shutdown => return false,
        }
        true
    }

    fn start(&mut self, settings: AutoClickSettings) {
        self.settings = settings.sanitized();
        self.clicks = 0;
        self.completed = false;
        self.step = None;
        self.pc = 0;
        self.pending = None;
        self.program.clear();
        self.publish(|state| {
            state.clicks = 0;
            state.error = None;
            state.limit_reached = false;
            state.completed = false;
            state.step = None;
        });

        if self.settings.mode == AutoClickMode::Script {
            match parse_script(&self.settings.script) {
                Ok(script) => {
                    self.program = flatten_script(&script, self.settings.button);
                }
                Err(err) => {
                    self.phase = AutoClickPhase::Stopped;
                    self.countdown_until = None;
                    self.next_at = None;
                    self.publish(|state| {
                        state.phase = AutoClickPhase::Stopped;
                        state.countdown_until = None;
                        state.error = Some(err.to_string());
                    });
                    return;
                }
            }
        }

        if let Err(err) = self.ensure_device() {
            self.phase = AutoClickPhase::Stopped;
            self.countdown_until = None;
            self.next_at = None;
            self.publish(|state| {
                state.phase = AutoClickPhase::Stopped;
                state.countdown_until = None;
                state.error = Some(err);
            });
            return;
        }

        let delay = self.settings.start_delay();
        if delay.is_zero() {
            self.enter_running();
        } else {
            self.phase = AutoClickPhase::Countdown;
            self.countdown_until = Some(Instant::now() + delay);
            self.next_at = None;
            let until = self.countdown_until;
            self.publish(|state| {
                state.phase = AutoClickPhase::Countdown;
                state.countdown_until = until;
                state.limit_reached = false;
                state.completed = false;
                state.step = None;
            });
        }
    }

    fn enter_running(&mut self) {
        self.phase = AutoClickPhase::Running;
        self.countdown_until = None;
        self.next_at = Some(Instant::now());
        if self.settings.mode == AutoClickMode::Script {
            self.pc = 0;
            self.pending = None;
            self.step = None;
        }
        self.publish(|state| {
            state.phase = AutoClickPhase::Running;
            state.countdown_until = None;
        });
    }

    fn stop_with_error(&mut self, err: String) {
        self.phase = AutoClickPhase::Stopped;
        self.countdown_until = None;
        self.next_at = None;
        self.pending = None;
        self.program.clear();
        self.pc = 0;
        self.step = None;
        self.completed = false;
        self.release_device();
        self.publish(|state| {
            state.phase = AutoClickPhase::Stopped;
            state.countdown_until = None;
            state.limit_reached = false;
            state.completed = false;
            state.step = None;
            state.error = Some(err);
        });
    }

    fn finish_limit_reached(&mut self) {
        self.phase = AutoClickPhase::Stopped;
        self.countdown_until = None;
        self.next_at = None;
        self.pending = None;
        self.program.clear();
        self.pc = 0;
        self.step = None;
        self.completed = false;
        self.release_device();
        let clicks = self.clicks;
        self.publish(|state| {
            state.phase = AutoClickPhase::Stopped;
            state.clicks = clicks;
            state.countdown_until = None;
            state.limit_reached = true;
            state.completed = false;
            state.step = None;
        });
    }

    fn finish_completed(&mut self) {
        self.phase = AutoClickPhase::Stopped;
        self.countdown_until = None;
        self.next_at = None;
        self.pending = None;
        self.program.clear();
        self.pc = 0;
        self.step = None;
        self.completed = true;
        self.release_device();
        let clicks = self.clicks;
        self.publish(|state| {
            state.phase = AutoClickPhase::Stopped;
            state.clicks = clicks;
            state.countdown_until = None;
            state.limit_reached = false;
            state.completed = true;
            state.step = None;
        });
    }

    fn ensure_device(&mut self) -> Result<(), String> {
        if self.device.is_none() {
            let device = create_virtual_pointer().map_err(|err| device_error_message(&err))?;
            self.device = Some(device);
        }
        if self.settings.mode == AutoClickMode::Script && self.keyboard.is_none() {
            let keyboard = create_virtual_keyboard().map_err(|err| device_error_message(&err))?;
            self.keyboard = Some(keyboard);
        }
        Ok(())
    }

    fn release_device(&mut self) {
        if let Some(device) = self.device.as_mut() {
            let _ = release_all(device);
        }
        if let Some(keyboard) = self.keyboard.as_mut() {
            let _ = release_all_keys(keyboard);
        }
        self.device = None;
        self.keyboard = None;
    }

    fn continuous_tick(&mut self) {
        if let Err(err) = self.perform_cycle() {
            self.stop_with_error(err);
            return;
        }

        let limit = self.settings.click_limit;
        if limit > 0 && self.clicks >= u64::from(limit) {
            self.finish_limit_reached();
            return;
        }

        let delay = self.settings.delay_ms(&mut self.rng);
        self.next_at = Some(Instant::now() + Duration::from_millis(delay));
    }

    fn perform_cycle(&mut self) -> Result<(), String> {
        let shared = Arc::clone(&self.shared);
        let settings = self.settings.clone();
        let mut clicks = self.clicks;
        {
            let device = self
                .device
                .as_mut()
                .ok_or_else(|| "Mouse virtual não inicializado.".to_string())?;
            let key = button_key_code(settings.button);
            let hold = (settings.interval_ms / 4)
                .clamp(5, 40)
                .min(settings.interval_ms.max(1));
            let cycle_clicks = settings.clicks_per_cycle.clamp(1, 3);
            let limit = settings.click_limit;

            for index in 0..cycle_clicks {
                if limit > 0 && clicks >= u64::from(limit) {
                    break;
                }
                emit_button(device, key, true)?;
                thread::sleep(Duration::from_millis(u64::from(hold)));
                emit_button(device, key, false)?;
                clicks += 1;
                publish_to(&shared, |state| state.clicks = clicks);
                if index + 1 < cycle_clicks {
                    thread::sleep(MULTI_CLICK_GAP);
                }
            }
        }
        self.clicks = clicks;
        Ok(())
    }

    fn script_tick(&mut self) {
        if self.pending.is_none() {
            if self.pc >= self.program.len() {
                self.finish_completed();
                return;
            }
            let op = self.program[self.pc].clone();
            self.pc += 1;
            self.set_step(Some(op.label()));
            match op {
                RuntimeOp::Move { x, y } => {
                    if let Err(err) = self.emit_move(x, y) {
                        self.stop_with_error(err);
                        return;
                    }
                    self.next_at = Some(Instant::now() + MOVE_SETTLE);
                    return;
                }
                RuntimeOp::Wait { ms } => {
                    self.pending = Some(PendingOp::Wait);
                    self.next_at = Some(Instant::now() + Duration::from_millis(ms));
                    return;
                }
                RuntimeOp::Click { button, count } => {
                    self.pending = Some(PendingOp::Click {
                        button,
                        remaining: count,
                    });
                }
                RuntimeOp::Key {
                    modifiers,
                    key,
                    count,
                } => {
                    self.pending = Some(PendingOp::Key {
                        modifiers,
                        key,
                        remaining: count,
                    });
                }
            }
        }

        let Some(pending) = self.pending.take() else {
            return;
        };
        match pending {
            PendingOp::Wait => {
                self.next_at = Some(Instant::now());
            }
            PendingOp::Click { button, remaining } => {
                if let Err(err) = self.perform_script_click(button) {
                    self.stop_with_error(err);
                    return;
                }
                let limit = self.settings.click_limit;
                if limit > 0 && self.clicks >= u64::from(limit) {
                    self.finish_limit_reached();
                    return;
                }
                let left = remaining.saturating_sub(1);
                if left > 0 {
                    self.pending = Some(PendingOp::Click {
                        button,
                        remaining: left,
                    });
                    self.next_at = Some(Instant::now() + MULTI_CLICK_GAP);
                } else {
                    self.next_at = Some(Instant::now());
                }
            }
            PendingOp::Key {
                modifiers,
                key,
                remaining,
            } => {
                if let Err(err) = self.perform_script_key(&modifiers, key) {
                    self.stop_with_error(err);
                    return;
                }
                let left = remaining.saturating_sub(1);
                if left > 0 {
                    self.pending = Some(PendingOp::Key {
                        modifiers,
                        key,
                        remaining: left,
                    });
                    self.next_at = Some(Instant::now() + MULTI_CLICK_GAP);
                } else {
                    self.next_at = Some(Instant::now());
                }
            }
        }
    }

    fn set_step(&mut self, step: Option<String>) {
        if self.step == step {
            return;
        }
        self.step = step.clone();
        self.publish(|state| state.step = step);
    }

    fn emit_move(&mut self, x: u32, y: u32) -> Result<(), String> {
        let width = self.settings.screen_width;
        let height = self.settings.screen_height;
        let device = self
            .device
            .as_mut()
            .ok_or_else(|| "Mouse virtual não inicializado.".to_string())?;
        emit_absolute_move(device, x, y, width, height)
    }

    fn perform_script_click(&mut self, button: AutoClickButton) -> Result<(), String> {
        let shared = Arc::clone(&self.shared);
        let mut clicks = self.clicks;
        {
            let device = self
                .device
                .as_mut()
                .ok_or_else(|| "Mouse virtual não inicializado.".to_string())?;
            let key = button_key_code(button);
            emit_button(device, key, true)?;
            thread::sleep(SCRIPT_CLICK_HOLD);
            emit_button(device, key, false)?;
        }
        clicks += 1;
        self.clicks = clicks;
        publish_to(&shared, |state| state.clicks = clicks);
        Ok(())
    }

    fn perform_script_key(
        &mut self,
        modifiers: &[AutoClickKey],
        key: AutoClickKey,
    ) -> Result<(), String> {
        let keyboard = self
            .keyboard
            .as_mut()
            .ok_or_else(|| "Teclado virtual não inicializado.".to_string())?;
        for &modifier in modifiers {
            emit_button(keyboard, key_to_evdev(modifier), true)?;
        }
        let code = key_to_evdev(key);
        emit_button(keyboard, code, true)?;
        thread::sleep(SCRIPT_CLICK_HOLD);
        emit_button(keyboard, code, false)?;
        for &modifier in modifiers.iter().rev() {
            emit_button(keyboard, key_to_evdev(modifier), false)?;
        }
        Ok(())
    }
}

fn key_to_evdev(key: AutoClickKey) -> KeyCode {
    match key {
        AutoClickKey::A => KeyCode::KEY_A,
        AutoClickKey::B => KeyCode::KEY_B,
        AutoClickKey::C => KeyCode::KEY_C,
        AutoClickKey::D => KeyCode::KEY_D,
        AutoClickKey::E => KeyCode::KEY_E,
        AutoClickKey::F => KeyCode::KEY_F,
        AutoClickKey::G => KeyCode::KEY_G,
        AutoClickKey::H => KeyCode::KEY_H,
        AutoClickKey::I => KeyCode::KEY_I,
        AutoClickKey::J => KeyCode::KEY_J,
        AutoClickKey::K => KeyCode::KEY_K,
        AutoClickKey::L => KeyCode::KEY_L,
        AutoClickKey::M => KeyCode::KEY_M,
        AutoClickKey::N => KeyCode::KEY_N,
        AutoClickKey::O => KeyCode::KEY_O,
        AutoClickKey::P => KeyCode::KEY_P,
        AutoClickKey::Q => KeyCode::KEY_Q,
        AutoClickKey::R => KeyCode::KEY_R,
        AutoClickKey::S => KeyCode::KEY_S,
        AutoClickKey::T => KeyCode::KEY_T,
        AutoClickKey::U => KeyCode::KEY_U,
        AutoClickKey::V => KeyCode::KEY_V,
        AutoClickKey::W => KeyCode::KEY_W,
        AutoClickKey::X => KeyCode::KEY_X,
        AutoClickKey::Y => KeyCode::KEY_Y,
        AutoClickKey::Z => KeyCode::KEY_Z,
        AutoClickKey::Num0 => KeyCode::KEY_0,
        AutoClickKey::Num1 => KeyCode::KEY_1,
        AutoClickKey::Num2 => KeyCode::KEY_2,
        AutoClickKey::Num3 => KeyCode::KEY_3,
        AutoClickKey::Num4 => KeyCode::KEY_4,
        AutoClickKey::Num5 => KeyCode::KEY_5,
        AutoClickKey::Num6 => KeyCode::KEY_6,
        AutoClickKey::Num7 => KeyCode::KEY_7,
        AutoClickKey::Num8 => KeyCode::KEY_8,
        AutoClickKey::Num9 => KeyCode::KEY_9,
        AutoClickKey::F1 => KeyCode::KEY_F1,
        AutoClickKey::F2 => KeyCode::KEY_F2,
        AutoClickKey::F3 => KeyCode::KEY_F3,
        AutoClickKey::F4 => KeyCode::KEY_F4,
        AutoClickKey::F5 => KeyCode::KEY_F5,
        AutoClickKey::F6 => KeyCode::KEY_F6,
        AutoClickKey::F7 => KeyCode::KEY_F7,
        AutoClickKey::F8 => KeyCode::KEY_F8,
        AutoClickKey::F9 => KeyCode::KEY_F9,
        AutoClickKey::F10 => KeyCode::KEY_F10,
        AutoClickKey::F11 => KeyCode::KEY_F11,
        AutoClickKey::F12 => KeyCode::KEY_F12,
        AutoClickKey::Enter => KeyCode::KEY_ENTER,
        AutoClickKey::Space => KeyCode::KEY_SPACE,
        AutoClickKey::Tab => KeyCode::KEY_TAB,
        AutoClickKey::Backspace => KeyCode::KEY_BACKSPACE,
        AutoClickKey::Delete => KeyCode::KEY_DELETE,
        AutoClickKey::Insert => KeyCode::KEY_INSERT,
        AutoClickKey::Escape => KeyCode::KEY_ESC,
        AutoClickKey::Home => KeyCode::KEY_HOME,
        AutoClickKey::End => KeyCode::KEY_END,
        AutoClickKey::PageUp => KeyCode::KEY_PAGEUP,
        AutoClickKey::PageDown => KeyCode::KEY_PAGEDOWN,
        AutoClickKey::Up => KeyCode::KEY_UP,
        AutoClickKey::Down => KeyCode::KEY_DOWN,
        AutoClickKey::Left => KeyCode::KEY_LEFT,
        AutoClickKey::Right => KeyCode::KEY_RIGHT,
        AutoClickKey::Ctrl => KeyCode::KEY_LEFTCTRL,
        AutoClickKey::Shift => KeyCode::KEY_LEFTSHIFT,
        AutoClickKey::Alt => KeyCode::KEY_LEFTALT,
        AutoClickKey::Super => KeyCode::KEY_LEFTMETA,
        AutoClickKey::Minus => KeyCode::KEY_MINUS,
        AutoClickKey::Equal => KeyCode::KEY_EQUAL,
        AutoClickKey::Comma => KeyCode::KEY_COMMA,
        AutoClickKey::Dot => KeyCode::KEY_DOT,
        AutoClickKey::Slash => KeyCode::KEY_SLASH,
        AutoClickKey::Backslash => KeyCode::KEY_BACKSLASH,
        AutoClickKey::Semicolon => KeyCode::KEY_SEMICOLON,
    }
}

fn create_virtual_keyboard() -> io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for key in AutoClickKey::ALL {
        keys.insert(key_to_evdev(key));
    }
    VirtualDevice::builder()?
        .name("RDE AutoClick virtual keyboard")
        .with_keys(&keys)?
        .build()
}

fn button_key_code(button: AutoClickButton) -> KeyCode {
    match button {
        AutoClickButton::Left => KeyCode::BTN_LEFT,
        AutoClickButton::Right => KeyCode::BTN_RIGHT,
        AutoClickButton::Middle => KeyCode::BTN_MIDDLE,
    }
}

fn create_virtual_pointer() -> io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    keys.insert(KeyCode::BTN_LEFT);
    keys.insert(KeyCode::BTN_RIGHT);
    keys.insert(KeyCode::BTN_MIDDLE);

    // `INPUT_PROP_POINTER` + eixos absolutos fazem o libinput classificar o
    // dispositivo como mouse/ponteiro com posição absoluta (o mesmo caminho
    // de uma mesa digitalizadora sem caneta), sem depender de protocolos
    // específicos do compositor.
    let mut properties = AttributeSet::<PropType>::new();
    properties.insert(PropType::POINTER);

    let abs_x = UinputAbsSetup::new(
        AbsoluteAxisCode::ABS_X,
        AbsInfo::new(0, 0, ABS_MAX, 0, 0, 0),
    );
    let abs_y = UinputAbsSetup::new(
        AbsoluteAxisCode::ABS_Y,
        AbsInfo::new(0, 0, ABS_MAX, 0, 0, 0),
    );

    VirtualDevice::builder()?
        .name("RDE AutoClick virtual mouse")
        .with_keys(&keys)?
        .with_properties(&properties)?
        .with_absolute_axis(&abs_x)?
        .with_absolute_axis(&abs_y)?
        .build()
}

/// Converte uma coordenada lógica da tela para a faixa absoluta do uinput.
///
/// O libinput transforma `valor / 32768 * largura` de volta para pixels; por
/// isso usamos 32768 como escala e limitamos o resultado a `ABS_MAX`.
fn absolute_axis_value(coordinate: u32, dimension: u32) -> i32 {
    if dimension <= 1 {
        return 0;
    }
    let max_coordinate = dimension - 1;
    let coordinate = u64::from(coordinate.min(max_coordinate));
    let dimension = u64::from(dimension);
    ((coordinate * ABS_RANGE + dimension / 2) / dimension).min(ABS_MAX as u64) as i32
}

fn emit_absolute_move(
    device: &mut VirtualDevice,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let abs_x = absolute_axis_value(x, width);
    let abs_y = absolute_axis_value(y, height);
    device
        .emit(&[
            InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_X.0, abs_x),
            InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_Y.0, abs_y),
        ])
        .map_err(|err| format!("Falha ao mover o ponteiro virtual: {err}"))
}

fn emit_button(device: &mut VirtualDevice, key: KeyCode, pressed: bool) -> Result<(), String> {
    let event = InputEvent::new(EventType::KEY.0, key.0, i32::from(pressed));
    device
        .emit(&[event])
        .map_err(|err| format!("Falha ao enviar o clique pelo mouse virtual: {err}"))
}

fn release_all(device: &mut VirtualDevice) -> io::Result<()> {
    for key in [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE] {
        device.emit(&[InputEvent::new(EventType::KEY.0, key.0, 0)])?;
    }
    Ok(())
}

fn release_all_keys(device: &mut VirtualDevice) -> io::Result<()> {
    for key in AutoClickKey::ALL {
        device.emit(&[InputEvent::new(EventType::KEY.0, key_to_evdev(key).0, 0)])?;
    }
    Ok(())
}

fn device_error_message(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::PermissionDenied => "Sem permissão em /dev/uinput. Entre no grupo input ou instale a regra udev do RDE e faça login novamente.".to_string(),
        io::ErrorKind::NotFound => "Dispositivo /dev/uinput não encontrado. Ative o módulo uinput do kernel (sudo modprobe uinput).".to_string(),
        _ => format!("Não foi possível criar o mouse virtual: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_sanitized() {
        let defaults = AutoClickSettings::default();
        assert_eq!(defaults.click_limit, 1);
        assert_eq!(defaults.start_delay_secs, 2);

        let settings = AutoClickSettings {
            interval_ms: 1,
            jitter_ms: 500,
            button: AutoClickButton::Middle,
            clicks_per_cycle: 9,
            start_delay_secs: 200_000,
            click_limit: 9_000_000,
            screen_width: 0,
            screen_height: 500_000,
            ..AutoClickSettings::default()
        }
        .sanitized();
        assert_eq!(settings.interval_ms, 10);
        assert_eq!(settings.jitter_ms, 9);
        assert_eq!(settings.clicks_per_cycle, 3);
        assert_eq!(settings.start_delay_secs, MAX_START_DELAY_SECS);
        assert_eq!(settings.start_delay(), Duration::from_secs(u64::from(MAX_START_DELAY_SECS)));
        assert_eq!(settings.click_limit, 1_000_000);
        assert_eq!(settings.screen_width, 1);
        assert_eq!(settings.screen_height, 100_000);
    }

    #[test]
    fn jitter_stays_within_bounds() {
        let mut rng = JitterRng::new();
        let settings = AutoClickSettings {
            interval_ms: 100,
            jitter_ms: 25,
            ..AutoClickSettings::default()
        };
        for _ in 0..1_000 {
            let delay = settings.delay_ms(&mut rng);
            assert!((75..=125).contains(&delay), "delay fora da faixa: {delay}");
        }
    }

    #[test]
    fn unlimited_interval_never_drops_below_one_millisecond() {
        let mut rng = JitterRng::new();
        let settings = AutoClickSettings {
            interval_ms: 10,
            jitter_ms: 10,
            ..AutoClickSettings::default()
        }
        .sanitized();
        for _ in 0..100 {
            assert!(settings.delay_ms(&mut rng) >= 1);
        }
    }

    #[test]
    fn absolute_coordinates_map_to_full_axis_range() {
        assert_eq!(absolute_axis_value(0, 1920), 0);
        assert_eq!(absolute_axis_value(960, 1920), 16_384);
        assert_eq!(absolute_axis_value(1919, 1920), 32_751);
        assert_eq!(absolute_axis_value(540, 1080), 16_384);
        assert_eq!(absolute_axis_value(9999, 1920), 32_751);
        assert_eq!(absolute_axis_value(10, 1), 0);
    }

    #[test]
    fn script_flatten_expands_repeats_and_default_button() {
        let script =
            parse_script("move 10 20\nrepeat 2 {\n  click\n  click right 3\n  wait 1s\n}").unwrap();
        let ops = flatten_script(&script, AutoClickButton::Middle);
        assert_eq!(ops.len(), 7);
        assert!(matches!(ops[0], RuntimeOp::Move { x: 10, y: 20 }));
        assert!(matches!(
            ops[1],
            RuntimeOp::Click {
                button: AutoClickButton::Middle,
                count: 1
            }
        ));
        assert!(matches!(
            ops[2],
            RuntimeOp::Click {
                button: AutoClickButton::Right,
                count: 3
            }
        ));
        assert!(matches!(ops[3], RuntimeOp::Wait { ms: 1_000 }));
        assert!(matches!(
            ops[4],
            RuntimeOp::Click {
                button: AutoClickButton::Middle,
                count: 1
            }
        ));
    }

    #[test]
    fn runtime_op_labels_are_friendly() {
        assert_eq!(
            RuntimeOp::Move { x: 500, y: 300 }.label(),
            "Mover para (500, 300)"
        );
        assert_eq!(
            RuntimeOp::Click {
                button: AutoClickButton::Left,
                count: 2
            }
            .label(),
            "Clicar 2× (esquerdo)"
        );
        assert_eq!(RuntimeOp::Wait { ms: 1_500 }.label(), "Aguardar 1,5 s");
        assert_eq!(
            RuntimeOp::Key {
                modifiers: vec![AutoClickKey::Ctrl],
                key: AutoClickKey::C,
                count: 1,
            }
            .label(),
            "Tecla Ctrl+C"
        );
        assert_eq!(
            RuntimeOp::Key {
                modifiers: vec![],
                key: AutoClickKey::Enter,
                count: 2,
            }
            .label(),
            "Tecla Enter (2×)"
        );
    }
}
