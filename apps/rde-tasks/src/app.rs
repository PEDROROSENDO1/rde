//! Estado, mensagens e efeitos do gerenciador de tarefas do RocketDesktop.
//!
//! A UI é síncrona sobre o estado em memória; leitura de `/proc`, `statvfs`,
//! caminhos XDG e chamadas ao `systemctl` rodam em tarefas bloqueantes fora
//! da thread da interface.

use crate::sys::autostart::{self, AutostartEntry, CatalogApp};
use crate::sys::procfs::{SampleResult, Sampler, SystemStats};
use crate::sys::run_blocking;
use crate::sys::systemd::{self, Scope, ServiceAction, ServiceInfo};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::{Subscription, Task, window};
use rde_core::{RdeConfig, ThemeTokens};
use rde_ui::RdeTheme;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const TOAST_LIFETIME: Duration = Duration::from_secs(5);
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
pub const HISTORY_CAP: usize = 60;

pub const PROCESS_SEARCH_INPUT: &str = "rde_tasks_process_search";
pub const SERVICE_SEARCH_INPUT: &str = "rde_tasks_service_search";
pub const CATALOG_SEARCH_INPUT: &str = "rde_tasks_catalog_search";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Processes,
    Performance,
    Autostart,
    Services,
    About,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Processes => "Processos",
            Self::Performance => "Desempenho",
            Self::Autostart => "Apps de Inicialização",
            Self::Services => "Serviços systemd",
            Self::About => "Sobre",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSort {
    Cpu,
    Memory,
    Name,
    Pid,
}

impl ProcessSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "Memória",
            Self::Name => "Nome",
            Self::Pid => "PID",
        }
    }

    pub fn defaults_desc(self) -> bool {
        matches!(self, Self::Cpu | Self::Memory)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceFilter {
    All,
    Running,
    Enabled,
    Failed,
}

impl ServiceFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Running => "Ativos",
            Self::Enabled => "Habilitados",
            Self::Failed => "Falhas",
        }
    }

    pub fn matches(self, service: &ServiceInfo) -> bool {
        match self {
            Self::All => true,
            Self::Running => service.is_active(),
            Self::Enabled => {
                service.unit_file_state == "enabled"
                    || service.unit_file_state == "enabled-runtime"
                    || service.unit_file_state == "indirect"
                    || service.unit_file_state == "linked"
                    || service.unit_file_state == "linked-runtime"
            }
            Self::Failed => service.is_failed(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub enum Modal {
    ConfirmKill { pid: u32, name: String, force: bool },
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub kind: ToastKind,
    pub created: Instant,
}

#[derive(Debug, Clone)]
pub enum Message {
    Tab(Tab),
    HeaderBar(rde_ui::HeaderBarAction),
    WindowResolved(Option<window::Id>),
    WindowResized(window::Id, iced::Size),
    WindowFocused(window::Id, bool),
    AppearanceChanged,
    KeyPressed { key: Key, modifiers: Modifiers },
    Noop,
    Tick,

    // Sampling
    SampleReady(Result<SampleResult, String>),
    TogglePaused,
    RefreshNow,

    // Processes
    ProcessSearchChanged(String),
    ClearProcessSearch,
    SortProcesses(ProcessSort),
    SelectProcess(u32),
    RequestKill { pid: u32, name: String, force: bool },
    ConfirmKill,
    CancelModal,
    KillDone(Result<String, String>),

    // Autostart
    AutostartLoaded(Result<Vec<AutostartEntry>, String>),
    ToggleAutostart { id: String, enabled: bool },
    RemoveAutostart(String),
    AutostartActionDone(Result<String, String>),
    OpenCatalog,
    CloseCatalog,
    CatalogSearchChanged(String),
    CatalogLoaded(Result<Vec<CatalogApp>, String>),
    AddCatalogApp(String),
    CatalogAddDone(Result<String, String>),

    // Services
    SetServiceScope(Scope),
    ServicesLoaded(Result<Vec<ServiceInfo>, String>),
    ServiceSearchChanged(String),
    ClearServiceSearch,
    SetServiceFilter(ServiceFilter),
    SelectService(String),
    RequestServiceAction { unit: String, action: ServiceAction },
    ServiceActionDone(Result<String, String>),

    // Toast
    DismissToast,
}

pub struct TasksApp {
    pub active_tab: Tab,
    pub theme: RdeTheme,
    pub window: Option<window::Id>,
    pub window_focused: bool,

    sampler: Arc<Sampler>,
    pub processes: Vec<crate::sys::procfs::ProcessInfo>,
    pub stats: SystemStats,
    pub has_sample: bool,
    pub cpu_history: VecDeque<f32>,
    pub mem_history: VecDeque<f32>,
    pub sampling: bool,
    pub paused: bool,
    pub process_search: String,
    pub process_sort: ProcessSort,
    pub sort_desc: bool,
    pub selected_pid: Option<u32>,
    pub modal: Option<Modal>,

    pub autostart_entries: Vec<AutostartEntry>,
    pub autostart_loading: bool,
    pub autostart_busy: bool,
    pub autostart_error: Option<String>,
    pub catalog_open: bool,
    pub catalog_loading: bool,
    pub catalog_busy: bool,
    pub catalog_apps: Vec<CatalogApp>,
    pub catalog_search: String,

    pub services: Vec<ServiceInfo>,
    pub services_loading: bool,
    pub service_scope: Scope,
    pub service_busy: bool,
    pub service_error: Option<String>,
    pub service_search: String,
    pub service_filter: ServiceFilter,
    pub selected_service: Option<String>,

    pub toast: Option<Toast>,
}

impl TasksApp {
    pub fn boot() -> (Self, Task<Message>) {
        let config = RdeConfig::load();
        let theme = RdeTheme::from_tokens(ThemeTokens::load_for(config.theme_mode));
        // Aba inicial opcional via ambiente (atalhos de desktop e diagnóstico).
        let active_tab = parse_tab_arg(
            &std::env::var("RDE_TASKS_TAB").unwrap_or_default(),
        );
        let mut app = Self {
            active_tab,
            theme,
            window: None,
            window_focused: true,
            sampler: Arc::new(Sampler::new()),
            processes: Vec::new(),
            stats: SystemStats::default(),
            has_sample: false,
            cpu_history: VecDeque::with_capacity(HISTORY_CAP),
            mem_history: VecDeque::with_capacity(HISTORY_CAP),
            sampling: false,
            paused: false,
            process_search: String::new(),
            process_sort: ProcessSort::Cpu,
            sort_desc: true,
            selected_pid: None,
            modal: None,
            autostart_entries: Vec::new(),
            autostart_loading: false,
            autostart_busy: false,
            autostart_error: None,
            catalog_open: false,
            catalog_loading: false,
            catalog_busy: false,
            catalog_apps: Vec::new(),
            catalog_search: String::new(),
            services: Vec::new(),
            services_loading: false,
            service_scope: Scope::User,
            service_busy: false,
            service_error: None,
            service_search: String::new(),
            service_filter: ServiceFilter::All,
            selected_service: None,
            toast: None,
        };
        let window_task = window::oldest().map(Message::WindowResolved);
        let initial = match active_tab {
            Tab::Autostart => Task::batch([window_task, app.load_autostart()]),
            Tab::Services => Task::batch([window_task, app.load_services()]),
            _ => Task::batch([window_task, app.request_sample()]),
        };
        (app, initial)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let appearance = Subscription::run(watch_appearance).map(|()| Message::AppearanceChanged);
        let events = iced::event::listen_with(|event, _status, window_id| match event {
            iced::Event::Window(window::Event::Focused) => {
                Some(Message::WindowFocused(window_id, true))
            }
            iced::Event::Window(window::Event::Unfocused) => {
                Some(Message::WindowFocused(window_id, false))
            }
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key, modifiers, ..
            }) => Some(Message::KeyPressed { key, modifiers }),
            _ => None,
        });
        let opened = window::open_events().map(|id| Message::WindowResolved(Some(id)));
        let resize = window::resize_events().map(|(id, size)| Message::WindowResized(id, size));
        Subscription::batch([
            appearance,
            events,
            opened,
            resize,
            iced::time::every(SAMPLE_INTERVAL).map(|_| Message::Tick),
        ])
    }

    pub fn visible_processes(&self) -> Vec<&crate::sys::procfs::ProcessInfo> {
        let needle = self.process_search.trim().to_lowercase();
        let mut rows: Vec<&crate::sys::procfs::ProcessInfo> = self
            .processes
            .iter()
            .filter(|proc_info| {
                if needle.is_empty() {
                    return true;
                }
                proc_info.name.to_lowercase().contains(&needle)
                    || proc_info.cmdline.to_lowercase().contains(&needle)
                    || proc_info.user.to_lowercase().contains(&needle)
                    || proc_info.pid.to_string().contains(&needle)
            })
            .collect();
        let desc = self.sort_desc;
        rows.sort_by(|a, b| {
            let ordering = match self.process_sort {
                ProcessSort::Cpu => a
                    .cpu_pct
                    .partial_cmp(&b.cpu_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.pid.cmp(&b.pid)),
                ProcessSort::Memory => a
                    .mem_bytes
                    .cmp(&b.mem_bytes)
                    .then_with(|| a.pid.cmp(&b.pid)),
                ProcessSort::Name => a
                    .name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.pid.cmp(&b.pid)),
                ProcessSort::Pid => a.pid.cmp(&b.pid),
            };
            if desc { ordering.reverse() } else { ordering }
        });
        rows
    }

    pub fn selected_process(&self) -> Option<&crate::sys::procfs::ProcessInfo> {
        let pid = self.selected_pid?;
        self.processes.iter().find(|proc_info| proc_info.pid == pid)
    }

    pub fn visible_services(&self) -> Vec<&ServiceInfo> {
        let needle = self.service_search.trim().to_lowercase();
        self.services
            .iter()
            .filter(|service| self.service_filter.matches(service))
            .filter(|service| {
                if needle.is_empty() {
                    return true;
                }
                service.unit.to_lowercase().contains(&needle)
                    || service.description.to_lowercase().contains(&needle)
                    || service.status_label().to_lowercase().contains(&needle)
            })
            .collect()
    }

    pub fn selected_service(&self) -> Option<&ServiceInfo> {
        let unit = self.selected_service.as_deref()?;
        self.services.iter().find(|service| service.unit == unit)
    }

    pub fn visible_catalog(&self) -> Vec<&CatalogApp> {
        let needle = self.catalog_search.trim().to_lowercase();
        self.catalog_apps
            .iter()
            .filter(|app| {
                if needle.is_empty() {
                    return true;
                }
                app.name.to_lowercase().contains(&needle)
                    || app.id.to_lowercase().contains(&needle)
                    || app.comment.to_lowercase().contains(&needle)
            })
            .collect()
    }

    pub fn push_toast(&mut self, kind: ToastKind, message: impl Into<String>) {
        self.toast = Some(Toast {
            message: message.into(),
            kind,
            created: Instant::now(),
        });
    }

    fn request_sample(&self) -> Task<Message> {
        let sampler = Arc::clone(&self.sampler);
        Task::perform(
            run_blocking(move || sampler.collect()),
            Message::SampleReady,
        )
    }

    fn load_autostart(&mut self) -> Task<Message> {
        if self.autostart_loading {
            return Task::none();
        }
        self.autostart_loading = true;
        self.autostart_error = None;
        Task::perform(
            run_blocking(autostart::scan_autostart),
            Message::AutostartLoaded,
        )
    }

    fn load_services(&mut self) -> Task<Message> {
        if self.services_loading {
            return Task::none();
        }
        self.services_loading = true;
        self.service_error = None;
        let scope = self.service_scope;
        Task::perform(
            run_blocking(move || systemd::list_services(scope)),
            Message::ServicesLoaded,
        )
    }

    fn load_catalog(&mut self) -> Task<Message> {
        if self.catalog_loading {
            return Task::none();
        }
        self.catalog_loading = true;
        Task::perform(
            run_blocking(autostart::scan_catalog),
            Message::CatalogLoaded,
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::HeaderBar(action) => {
                let Some(window_id) = self.window else {
                    return Task::none();
                };
                action.task(window_id)
            }
            Message::WindowResolved(id) => {
                if let Some(id) = id {
                    self.window = Some(id);
                    return window::size(id).map(move |size| Message::WindowResized(id, size));
                }
                Task::none()
            }
            Message::WindowResized(id, size) => {
                self.window = Some(id);
                rde_ui::apply_window_blur_with_bottom_inset(id, size, true, 29.0)
            }
            Message::WindowFocused(id, focused) => {
                self.window = Some(id);
                self.window_focused = focused;
                Task::none()
            }
            Message::AppearanceChanged => {
                let appearance = RdeConfig::load();
                self.theme = RdeTheme::from_tokens(ThemeTokens::load_for(appearance.theme_mode));
                Task::none()
            }
            Message::KeyPressed { key, modifiers } => self.handle_key(key, modifiers),
            Message::Noop => Task::none(),
            Message::Tick => self.on_tick(),
            Message::Tab(tab) => self.on_tab(tab),
            Message::TogglePaused => {
                self.paused = !self.paused;
                if self.paused {
                    self.push_toast(ToastKind::Info, "Atualização automática pausada");
                } else {
                    self.push_toast(ToastKind::Info, "Atualização automática retomada");
                    return self.request_sample();
                }
                Task::none()
            }
            Message::RefreshNow => match self.active_tab {
                Tab::Processes | Tab::Performance => {
                    if self.paused {
                        self.paused = false;
                    }
                    if self.sampling {
                        Task::none()
                    } else {
                        self.sampling = true;
                        self.request_sample()
                    }
                }
                Tab::Autostart => self.load_autostart(),
                Tab::Services => self.load_services(),
                Tab::About => Task::none(),
            },
            Message::SampleReady(result) => {
                self.sampling = false;
                match result {
                    Ok(sample) => self.apply_sample(sample),
                    Err(err) => {
                        if self.toast.is_none() {
                            self.push_toast(ToastKind::Error, err);
                        }
                    }
                }
                Task::none()
            }
            Message::ProcessSearchChanged(value) => {
                self.process_search = value;
                Task::none()
            }
            Message::ClearProcessSearch => {
                self.process_search.clear();
                Task::none()
            }
            Message::SortProcesses(key) => {
                if self.process_sort == key {
                    self.sort_desc = !self.sort_desc;
                } else {
                    self.process_sort = key;
                    self.sort_desc = key.defaults_desc();
                }
                Task::none()
            }
            Message::SelectProcess(pid) => {
                self.selected_pid = Some(pid);
                Task::none()
            }
            Message::RequestKill { pid, name, force } => {
                self.modal = Some(Modal::ConfirmKill { pid, name, force });
                Task::none()
            }
            Message::CancelModal => {
                self.modal = None;
                Task::none()
            }
            Message::ConfirmKill => {
                let Some(Modal::ConfirmKill { pid, name, force }) = self.modal.take() else {
                    return Task::none();
                };
                let verb = if force { "Forçando" } else { "Encerrando" };
                self.push_toast(ToastKind::Info, format!("{verb} {name} (PID {pid})…"));
                Task::perform(
                    run_blocking(move || {
                        crate::sys::procfs::kill_process(pid, force)?;
                        Ok(if force {
                            format!("Processo {pid} finalizado à força")
                        } else {
                            format!("Sinal de término enviado ao PID {pid}")
                        })
                    }),
                    Message::KillDone,
                )
            }
            Message::KillDone(result) => {
                match result {
                    Ok(message) => self.push_toast(ToastKind::Success, message),
                    Err(err) => self.push_toast(ToastKind::Error, err),
                }
                if self.paused {
                    Task::none()
                } else {
                    self.sampling = true;
                    self.request_sample()
                }
            }
            Message::AutostartLoaded(result) => {
                self.autostart_loading = false;
                match result {
                    Ok(entries) => {
                        self.autostart_error = None;
                        self.autostart_entries = entries;
                    }
                    Err(err) => {
                        self.autostart_error = Some(err.clone());
                        self.push_toast(ToastKind::Error, err);
                    }
                }
                Task::none()
            }
            Message::ToggleAutostart { id, enabled } => {
                if self.autostart_busy {
                    return Task::none();
                }
                let Some(entry) = self
                    .autostart_entries
                    .iter()
                    .find(|entry| entry.id == id)
                    .cloned()
                else {
                    return Task::none();
                };
                self.autostart_busy = true;
                Task::perform(
                    run_blocking(move || {
                        autostart::set_autostart_enabled(&entry, enabled)?;
                        Ok(if enabled {
                            format!("{} ativado na inicialização", entry.name)
                        } else {
                            format!("{} desativado da inicialização", entry.name)
                        })
                    }),
                    Message::AutostartActionDone,
                )
            }
            Message::RemoveAutostart(id) => {
                if self.autostart_busy {
                    return Task::none();
                }
                let Some(entry) = self
                    .autostart_entries
                    .iter()
                    .find(|entry| entry.id == id)
                    .cloned()
                else {
                    return Task::none();
                };
                self.autostart_busy = true;
                Task::perform(
                    run_blocking(move || {
                        autostart::remove_autostart(&entry)?;
                        Ok(if entry.system_path.is_some() {
                            format!("{} desativado na inicialização", entry.name)
                        } else {
                            format!("{} removido da inicialização", entry.name)
                        })
                    }),
                    Message::AutostartActionDone,
                )
            }
            Message::AutostartActionDone(result) => {
                self.autostart_busy = false;
                match result {
                    Ok(message) => self.push_toast(ToastKind::Success, message),
                    Err(err) => self.push_toast(ToastKind::Error, err),
                }
                self.load_autostart()
            }
            Message::OpenCatalog => {
                self.catalog_open = true;
                self.catalog_search.clear();
                self.load_catalog()
            }
            Message::CloseCatalog => {
                if !self.catalog_busy {
                    self.catalog_open = false;
                }
                Task::none()
            }
            Message::CatalogSearchChanged(value) => {
                self.catalog_search = value;
                Task::none()
            }
            Message::CatalogLoaded(result) => {
                self.catalog_loading = false;
                match result {
                    Ok(apps) => self.catalog_apps = apps,
                    Err(err) => {
                        self.catalog_open = false;
                        self.push_toast(ToastKind::Error, err);
                    }
                }
                Task::none()
            }
            Message::AddCatalogApp(id) => {
                if self.catalog_busy {
                    return Task::none();
                }
                let Some(app) = self.catalog_apps.iter().find(|app| app.id == id).cloned() else {
                    return Task::none();
                };
                self.catalog_busy = true;
                Task::perform(
                    run_blocking(move || {
                        autostart::add_autostart(&app)?;
                        Ok(format!("{} adicionado à inicialização", app.name))
                    }),
                    Message::CatalogAddDone,
                )
            }
            Message::CatalogAddDone(result) => {
                self.catalog_busy = false;
                match result {
                    Ok(message) => {
                        self.push_toast(ToastKind::Success, message);
                        self.catalog_open = false;
                        return self.load_autostart();
                    }
                    Err(err) => self.push_toast(ToastKind::Error, err),
                }
                Task::none()
            }
            Message::SetServiceScope(scope) => {
                if self.service_scope == scope {
                    return Task::none();
                }
                self.service_scope = scope;
                self.selected_service = None;
                self.services.clear();
                self.load_services()
            }
            Message::ServicesLoaded(result) => {
                self.services_loading = false;
                match result {
                    Ok(services) => {
                        self.service_error = None;
                        self.services = services;
                        if let Some(unit) = &self.selected_service
                            && !self.services.iter().any(|service| &service.unit == unit)
                        {
                            self.selected_service = None;
                        }
                    }
                    Err(err) => {
                        self.service_error = Some(err.clone());
                        self.push_toast(ToastKind::Error, err);
                    }
                }
                Task::none()
            }
            Message::ServiceSearchChanged(value) => {
                self.service_search = value;
                Task::none()
            }
            Message::ClearServiceSearch => {
                self.service_search.clear();
                Task::none()
            }
            Message::SetServiceFilter(filter) => {
                self.service_filter = filter;
                Task::none()
            }
            Message::SelectService(unit) => {
                self.selected_service = Some(unit);
                Task::none()
            }
            Message::RequestServiceAction { unit, action } => {
                if self.service_busy {
                    return Task::none();
                }
                self.service_busy = true;
                let scope = self.service_scope;
                let unit_for_task = unit.clone();
                Task::perform(
                    run_blocking(move || systemd::service_action(scope, action, &unit_for_task)),
                    Message::ServiceActionDone,
                )
            }
            Message::ServiceActionDone(result) => {
                self.service_busy = false;
                match result {
                    Ok(message) => self.push_toast(ToastKind::Success, message),
                    Err(err) => self.push_toast(ToastKind::Error, err),
                }
                self.load_services()
            }
            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
        }
    }

    fn on_tab(&mut self, tab: Tab) -> Task<Message> {
        self.active_tab = tab;
        match tab {
            Tab::Processes | Tab::Performance => {
                if !self.paused && !self.sampling {
                    return self.request_sample();
                }
                Task::none()
            }
            Tab::Autostart => self.load_autostart(),
            Tab::Services => self.load_services(),
            Tab::About => Task::none(),
        }
    }

    fn on_tick(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        if let Some(toast) = &self.toast
            && toast.created.elapsed() >= TOAST_LIFETIME
        {
            self.toast = None;
        }
        if !self.paused
            && !self.sampling
            && matches!(self.active_tab, Tab::Processes | Tab::Performance)
        {
            self.sampling = true;
            tasks.push(self.request_sample());
        }
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    fn apply_sample(&mut self, sample: SampleResult) {
        let stats = sample.stats;
        let used_pct = stats.mem_pct();
        push_history(&mut self.cpu_history, stats.cpu_pct);
        push_history(&mut self.mem_history, used_pct);
        let selected_exists = self
            .selected_pid
            .is_some_and(|pid| sample.processes.iter().any(|proc_info| proc_info.pid == pid));
        if !selected_exists {
            self.selected_pid = None;
        }
        self.processes = sample.processes;
        self.stats = stats;
        self.has_sample = true;
    }

    fn handle_key(&mut self, key: Key, _modifiers: Modifiers) -> Task<Message> {
        let escape = matches!(key.as_ref(), Key::Named(Named::Escape));
        if escape {
            if self.modal.is_some() {
                self.modal = None;
                return Task::none();
            }
            if self.catalog_open {
                self.catalog_open = false;
                return Task::none();
            }
            if !self.process_search.is_empty() {
                self.process_search.clear();
                return Task::none();
            }
            if !self.service_search.is_empty() {
                self.service_search.clear();
                return Task::none();
            }
            return Task::none();
        }
        if self.active_tab == Tab::Processes && self.modal.is_none() {
            let step: i32 = match key.as_ref() {
                Key::Named(Named::ArrowDown) => 1,
                Key::Named(Named::ArrowUp) => -1,
                Key::Named(Named::Home) => i32::MIN,
                Key::Named(Named::End) => i32::MAX,
                _ => 0,
            };
            if step != 0 {
                let rows = self.visible_processes();
                if rows.is_empty() {
                    return Task::none();
                }
                let current = self
                    .selected_pid
                    .and_then(|pid| rows.iter().position(|row| row.pid == pid));
                let next = match (step, current) {
                    (_, Some(_)) if step == i32::MIN => 0,
                    (_, Some(_)) if step == i32::MAX => rows.len() - 1,
                    (step, Some(index)) => {
                        let len = rows.len() as i32;
                        (index as i32 + step).clamp(0, len - 1) as usize
                    }
                    (i32::MIN, None) => 0,
                    (i32::MAX, None) => rows.len() - 1,
                    (1, None) => 0,
                    _ => rows.len().saturating_sub(1),
                };
                self.selected_pid = Some(rows[next].pid);
                return Task::none();
            }
            if matches!(key.as_ref(), Key::Named(Named::F5)) && !self.paused && !self.sampling {
                self.sampling = true;
                return self.request_sample();
            }
        }
        Task::none()
    }
}

fn parse_tab_arg(value: &str) -> Tab {
    match value.trim().to_lowercase().as_str() {
        "performance" | "desempenho" => Tab::Performance,
        "autostart" | "inicializacao" | "inicialização" => Tab::Autostart,
        "services" | "servicos" | "serviços" => Tab::Services,
        "about" | "sobre" => Tab::About,
        _ => Tab::Processes,
    }
}

fn push_history(history: &mut VecDeque<f32>, value: f32) {
    if history.len() >= HISTORY_CAP {
        history.pop_front();
    }
    history.push_back(value);
}

fn watch_appearance() -> impl iced::futures::Stream<Item = ()> {
    rde_platform::watch::config_watch()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(unit: &str, unit_file: &str, active: &str) -> ServiceInfo {
        ServiceInfo {
            unit: unit.to_string(),
            description: String::new(),
            load_state: "loaded".to_string(),
            active_state: active.to_string(),
            sub_state: String::new(),
            unit_file_state: unit_file.to_string(),
        }
    }

    #[test]
    fn parses_tab_arg() {
        assert_eq!(parse_tab_arg(""), Tab::Processes);
        assert_eq!(parse_tab_arg("desempenho"), Tab::Performance);
        assert_eq!(parse_tab_arg(" Autostart "), Tab::Autostart);
        assert_eq!(parse_tab_arg("serviços"), Tab::Services);
        assert_eq!(parse_tab_arg("sobre"), Tab::About);
    }

    #[test]
    fn history_caps_at_limit() {
        let mut history = VecDeque::new();
        for value in 0..(HISTORY_CAP + 5) {
            push_history(&mut history, value as f32);
        }
        assert_eq!(history.len(), HISTORY_CAP);
        assert_eq!(history.front().copied(), Some(5.0));
        assert_eq!(history.back().copied(), Some((HISTORY_CAP + 4) as f32));
    }

    #[test]
    fn service_filters_match_expected_states() {
        let running = service("a.service", "enabled", "active");
        let stopped = service("b.service", "disabled", "inactive");
        let failed = service("c.service", "enabled", "failed");
        assert!(ServiceFilter::All.matches(&failed));
        assert!(ServiceFilter::Running.matches(&running));
        assert!(!ServiceFilter::Running.matches(&stopped));
        assert!(ServiceFilter::Enabled.matches(&running));
        assert!(ServiceFilter::Enabled.matches(&failed));
        assert!(!ServiceFilter::Enabled.matches(&stopped));
        assert!(ServiceFilter::Failed.matches(&failed));
        assert!(!ServiceFilter::Failed.matches(&running));
    }
}
