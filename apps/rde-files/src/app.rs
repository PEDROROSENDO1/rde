//! Estado, mensagens e efeitos do gerenciador de arquivos.
//!
//! A UI é síncrona sobre o estado em memória; todo I/O de pasta e operações
//! (criar, renomear, colar, lixeira) roda em `Task`, fora da thread da UI. A
//! pasta atual é observada via `notify` (`rde-platform::watch::dir_watch`) e
//! recarrega sozinha quando algo muda por fora.

use crate::config::{FilesConfig, ViewMode};
use crate::fs::{self, ClipboardOp, EntryCategory, EntryInfo, Place, SortKey};
use crate::ops::{OpEvent, OpQueue, OperationProgress};
use crate::view;
use iced::futures::StreamExt as _;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::{Point, Size, Subscription, Task, window};
use rde_core::{RdeConfig, ThemeTokens};
use rde_platform::appimage::{self, InstalledAppImage};
use rde_platform::archive::{self, ArchiveFormat};
use rde_platform::storage::{self, DiskSnapshot, Filesystem, StorageError, VolumeInfo};
use rde_ui::RdeTheme;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use zeroize::Zeroize;

pub const NEW_FOLDER_INPUT_ID: &str = "rde_files_new_folder";
pub const RENAME_INPUT_ID: &str = "rde_files_rename";
pub const LOCATION_INPUT_ID: &str = "rde_files_location";
pub const SEARCH_INPUT_ID: &str = "rde_files_search";
pub const SCROLL_ID: &str = "rde_files_scroll";
pub const FORMAT_LABEL_INPUT_ID: &str = "rde_files_format_label";
pub const ELEVATE_PASSWORD_INPUT_ID: &str = "rde_files_elevate_password";
pub const COMPRESS_NAME_INPUT_ID: &str = "rde_files_compress_name";

const DOUBLE_CLICK: Duration = Duration::from_millis(400);

// Métricas de layout compartilhadas com a view para manter o item selecionado
// visível ao navegar por teclado sem depender de medir widgets a cada frame.
pub(crate) const LIST_ROW_HEIGHT: f32 = 34.0;
pub(crate) const LIST_ROW_SPACING: f32 = 1.0;
pub(crate) const GRID_CELL_HEIGHT: f32 = 120.0;
pub(crate) const GRID_SPACING: f32 = 8.0;
pub(crate) const GRID_PADDING_TOP: f32 = 4.0;
pub(crate) const GRID_PADDING_X: f32 = 20.0;
pub(crate) const GRID_MIN_CELL_WIDTH: f32 = 158.0;
const SIDEBAR_WIDTH: f32 = 225.0;
const CHROME_HEIGHT: f32 = 185.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct StatusMessage {
    pub text: String,
    pub kind: StatusKind,
}

/// Menu de contexto aberto: `target` é a entrada clicada (ou `None` quando o
/// clique foi em área vazia) e `position` é a posição do ponteiro na janela.
#[derive(Debug, Clone)]
pub struct ContextMenu {
    pub target: Option<PathBuf>,
    pub position: Point,
}

/// Operação de cópia/movimento em andamento na fila (exibida no progresso).
#[derive(Debug, Clone)]
pub struct ActiveOperation {
    pub id: u64,
    pub dest: PathBuf,
    pub cut: bool,
    pub current_name: String,
    pub done_items: usize,
    pub total_items: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub preparing: bool,
}

impl StatusMessage {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Info,
        }
    }

    pub fn success(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Success,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Error,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Files,
    Devices,
}

/// Operação de dispositivo aguardando autenticação administrativa.
#[derive(Debug, Clone)]
pub enum PendingDeviceOp {
    Mount(VolumeInfo),
    Unmount(VolumeInfo),
    Format {
        target: VolumeInfo,
        filesystem: Filesystem,
        label: String,
    },
}

impl PendingDeviceOp {
    pub fn description(&self) -> String {
        match self {
            Self::Mount(volume) => format!("montar “{}”", volume.title()),
            Self::Unmount(volume) => format!("desmontar “{}”", volume.title()),
            Self::Format {
                target, filesystem, ..
            } => format!("formatar “{}” como {}", target.title(), filesystem.label()),
        }
    }
}

/// Operação de dispositivo em andamento (para a UI mostrar o estado certo
/// sem depender do texto da mensagem de status).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceOpKind {
    Mount,
    Unmount,
    Format,
}

/// Diálogo modal aberto sobre a lista.
#[derive(Clone)]
pub enum Dialog {
    NewFolder {
        name: String,
        error: Option<String>,
    },
    Rename {
        target: PathBuf,
        name: String,
        error: Option<String>,
    },
    Delete {
        targets: Vec<PathBuf>,
    },
    Format {
        target: VolumeInfo,
        filesystem: Filesystem,
        label: String,
        error: Option<String>,
    },
    Elevate {
        pending: PendingDeviceOp,
        password: String,
        error: Option<String>,
    },
    Compress {
        paths: Vec<PathBuf>,
        name: String,
        format: ArchiveFormat,
        level: u8,
        error: Option<String>,
    },
}

impl fmt::Debug for Dialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NewFolder { name, error } => f
                .debug_struct("NewFolder")
                .field("name", name)
                .field("error", error)
                .finish(),
            Self::Rename {
                target,
                name,
                error,
            } => f
                .debug_struct("Rename")
                .field("target", target)
                .field("name", name)
                .field("error", error)
                .finish(),
            Self::Delete { targets } => f.debug_struct("Delete").field("targets", targets).finish(),
            Self::Format {
                target,
                filesystem,
                label,
                error,
            } => f
                .debug_struct("Format")
                .field("target", target)
                .field("filesystem", filesystem)
                .field("label", label)
                .field("error", error)
                .finish(),
            // Nunca imprime a senha em logs/debug.
            Self::Elevate { pending, error, .. } => f
                .debug_struct("Elevate")
                .field("pending", pending)
                .field("password", &"<redacted>")
                .field("error", error)
                .finish(),
            Self::Compress {
                paths,
                name,
                format,
                level,
                error,
            } => f
                .debug_struct("Compress")
                .field("paths", paths)
                .field("name", name)
                .field("format", format)
                .field("level", level)
                .field("error", error)
                .finish(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Navigate(PathBuf),
    Back,
    Forward,
    Up,
    Refresh,
    DirectoryChanged,
    Loaded {
        revision: u64,
        dir: PathBuf,
        result: Result<Vec<EntryInfo>, String>,
    },
    AppearanceChanged,

    LocationEditStart,
    LocationInput(String),
    LocationSubmit,
    LocationResolved(Result<(PathBuf, Option<PathBuf>), String>),
    LocationCancel,
    SearchInput(String),
    SearchClear,

    EntryClicked(PathBuf),
    ContextMenuOpen {
        path: Option<PathBuf>,
        position: Point,
    },
    ContextMenuClose,
    Noop,
    SelectAll,
    ActivateSelection,
    ModifiersChanged(Modifiers),
    KeyPressed {
        key: Key,
        modifiers: Modifiers,
        repeat: bool,
    },
    Scrolled {
        offset_y: f32,
        viewport_height: f32,
        viewport_width: f32,
    },
    WindowResized(Size),

    SetViewMode(ViewMode),
    ToggleHidden,
    SetSort(SortKey),

    NewFolderStart,
    RenameStart,
    DeleteStart,
    DialogInput(String),
    DialogSubmit,
    DialogCancel,

    CopySelection,
    CutSelection,
    Paste,

    FolderCreated(Result<PathBuf, String>),
    Renamed {
        result: Result<PathBuf, String>,
    },
    Deleted {
        paths: Vec<PathBuf>,
        result: Result<(), String>,
    },
    Operation(OpEvent),
    ConfigSaved(Result<(), String>),
    DismissStatus,

    DevicesOpen,
    DevicesClose,
    DevicesRefresh,
    DevicesChanged,
    DevicesLoaded {
        revision: u64,
        result: Result<DiskSnapshot, String>,
    },
    DeviceMount(PathBuf),
    DeviceUnmount(PathBuf),
    DeviceFormatStart(PathBuf),
    DeviceFormatFilesystem(Filesystem),
    DeviceMountResult {
        volume: VolumeInfo,
        result: Result<PathBuf, StorageError>,
    },
    DeviceUnmountResult {
        volume: VolumeInfo,
        result: Result<(), StorageError>,
    },
    DeviceFormatResult {
        target: VolumeInfo,
        filesystem: Filesystem,
        label: String,
        result: Result<(), StorageError>,
    },

    AppImageRun(PathBuf),
    AppImageLaunched {
        path: PathBuf,
        result: Result<(), String>,
    },
    AppImageInstall(PathBuf),
    AppImageInstalled {
        path: PathBuf,
        result: Result<InstalledAppImage, String>,
    },
    ExtractArchive(PathBuf),
    ArchiveExtracted {
        archive: PathBuf,
        dest: PathBuf,
        result: Result<(), String>,
    },
    CompressStart,
    CompressFormat(ArchiveFormat),
    CompressLevel(u8),
    ArchiveCompressed {
        dest: PathBuf,
        paths: Vec<PathBuf>,
        name: String,
        format: ArchiveFormat,
        level: u8,
        result: Result<(), String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DirWatchKey(PathBuf);

#[derive(Debug)]
pub struct FilesApp {
    pub theme: RdeTheme,
    pub config: FilesConfig,
    pub current_dir: PathBuf,
    pub entries: Vec<EntryInfo>,
    /// Índices de `entries` ordenados pela chave/direção atuais. Só é
    /// recalculado quando a pasta ou a ordenação mudam; a busca apenas filtra.
    sorted: Vec<usize>,
    /// Índices de `entries` já filtrados e ordenados; recalculado só quando a
    /// pasta, o filtro, ocultos ou a ordenação mudam (não a cada repaint).
    pub visible: Vec<usize>,
    /// `Path -> índice em entries` para buscas O(1) (seleção, rodapé, ativação).
    pub(crate) entry_index: HashMap<PathBuf, usize>,
    /// `Path -> posição em visible` para navegação/scroll O(1).
    visible_pos: HashMap<PathBuf, usize>,
    pub history: Vec<PathBuf>,
    pub history_index: usize,
    load_revision: u64,
    pub loading: bool,
    pending_reload: bool,
    pending_scroll: bool,
    pub load_error: Option<String>,
    pub selection: HashSet<PathBuf>,
    pub anchor: Option<PathBuf>,
    /// Item ativo para navegação por teclado (pode diferir do anchor de
    /// seleção com Shift).
    cursor: Option<PathBuf>,
    last_click: Option<(PathBuf, Instant)>,
    modifiers: Modifiers,
    window_size: Size,
    scroll_offset_y: f32,
    scroll_viewport_height: f32,
    scroll_viewport_width: f32,
    pub clipboard: Option<ClipboardOp>,
    pub query: String,
    pub location_edit: Option<String>,
    pub dialog: Option<Dialog>,
    pub context_menu: Option<ContextMenu>,
    pub status: Option<StatusMessage>,
    pub user_places: Vec<Place>,
    pub system_places: Vec<Place>,
    pub page: Page,
    pub devices: DiskSnapshot,
    pub devices_loading: bool,
    pub devices_error: Option<String>,
    devices_revision: u64,
    pub available_filesystems: Vec<Filesystem>,
    pub device_busy: Option<PathBuf>,
    pub device_op: Option<DeviceOpKind>,
    pub appimage_busy: Option<PathBuf>,
    pub archive_busy: Option<PathBuf>,
    /// Operação de arquivos (criar/renomear/excluir/colar) em andamento;
    /// serializa mutações e evita dois `paste` concorrentes no mesmo destino.
    pub(crate) fs_busy: bool,
    /// Ignora eventos do watcher causados pela própria operação recém-concluída.
    suppress_watch_until: Option<Instant>,
    op_queue: OpQueue,
    next_op_id: u64,
    pub active_op: Option<ActiveOperation>,
    /// IDs de trabalhos enfileirados que ainda não começaram.
    pub pending_ops: VecDeque<u64>,
}

impl FilesApp {
    fn boot() -> (Self, Task<Message>) {
        let config = FilesConfig::load();
        let appearance = RdeConfig::load();
        let theme = RdeTheme::from_tokens(ThemeTokens::load_for(appearance.theme_mode));
        let (current_dir, select) = fs::initial_location(std::env::args_os().skip(1));

        let mut selection = HashSet::new();
        let mut anchor = None;
        let mut cursor = None;
        let pending_scroll = select.is_some();
        if let Some(path) = select {
            selection.insert(path.clone());
            anchor = Some(path.clone());
            cursor = Some(path);
        }

        let user_places = fs::user_places();
        let system_places = fs::system_places();
        let available_filesystems = storage::available_filesystems();
        let (op_queue, op_rx) = OpQueue::start();
        let _ = OP_EVENT_RX.set(Mutex::new(Some(op_rx)));

        let mut app = Self {
            theme,
            config,
            user_places,
            system_places,
            page: Page::Files,
            devices: DiskSnapshot::default(),
            devices_loading: true,
            devices_error: None,
            devices_revision: 0,
            available_filesystems,
            device_busy: None,
            device_op: None,
            appimage_busy: None,
            archive_busy: None,
            fs_busy: false,
            suppress_watch_until: None,
            op_queue,
            next_op_id: 0,
            active_op: None,
            pending_ops: VecDeque::new(),
            current_dir: current_dir.clone(),
            entries: Vec::new(),
            sorted: Vec::new(),
            visible: Vec::new(),
            entry_index: HashMap::new(),
            visible_pos: HashMap::new(),
            history: vec![current_dir],
            history_index: 0,
            load_revision: 0,
            loading: true,
            pending_reload: false,
            pending_scroll,
            load_error: None,
            selection,
            anchor,
            cursor,
            last_click: None,
            modifiers: Modifiers::default(),
            window_size: Size::new(1120.0, 720.0),
            scroll_offset_y: 0.0,
            scroll_viewport_height: 0.0,
            scroll_viewport_width: 0.0,
            clipboard: None,
            query: String::new(),
            location_edit: None,
            dialog: None,
            context_menu: None,
            status: None,
        };
        let task = Task::batch([app.reload(), app.load_devices()]);
        (app, task)
    }

    pub fn window_title(&self) -> String {
        if self.page == Page::Devices {
            return "Dispositivos — Arquivos".to_string();
        }
        let name = self
            .current_dir
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Sistema de arquivos");
        format!("{name} — Arquivos")
    }

    pub fn can_back(&self) -> bool {
        self.history_index > 0
    }

    pub fn can_forward(&self) -> bool {
        self.history_index + 1 < self.history.len()
    }

    pub fn can_up(&self) -> bool {
        self.current_dir.parent().is_some()
    }

    fn subscription(&self) -> Subscription<Message> {
        let directory =
            Subscription::run_with(DirWatchKey(self.current_dir.clone()), watch_directory)
                .map(|()| Message::DirectoryChanged);
        let appearance = Subscription::run(watch_appearance).map(|()| Message::AppearanceChanged);
        let events = iced::event::listen_with(|event, status, _window| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key,
                modifiers,
                repeat,
                ..
            }) => {
                // Campos de texto consomem as teclas que editam (inclusive
                // Ctrl+C/V e Delete); só Escape continua chegando ao app para
                // fechar diálogos/limpar filtro.
                let escape = matches!(key.as_ref(), Key::Named(Named::Escape));
                if status == iced::event::Status::Captured && !escape {
                    None
                } else {
                    Some(Message::KeyPressed {
                        key,
                        modifiers,
                        repeat,
                    })
                }
            }
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                Some(Message::ModifiersChanged(modifiers))
            }
            _ => None,
        });
        let resize = window::resize_events().map(|(_window, size)| Message::WindowResized(size));
        let devices = Subscription::run(watch_devices).map(|()| Message::DevicesChanged);
        let operations = Subscription::run(operation_events).map(Message::Operation);

        Subscription::batch([directory, appearance, events, resize, devices, operations])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        // Qualquer ação fora do próprio menu (ou teclado, que trata Esc e
        // atalhos em `handle_key`) fecha o menu de contexto.
        if !matches!(
            message,
            Message::ContextMenuOpen { .. }
                | Message::ContextMenuClose
                | Message::Noop
                | Message::KeyPressed { .. }
                | Message::ModifiersChanged(_)
        ) {
            self.context_menu = None;
        }
        match message {
            Message::Navigate(path) => {
                self.status = None;
                return self.navigate(path, true, None);
            }
            Message::Back => {
                self.status = None;
                return self.go_back();
            }
            Message::Forward => {
                self.status = None;
                return self.go_forward();
            }
            Message::Up => {
                self.status = None;
                return self.go_up();
            }
            Message::Refresh => {
                self.status = None;
                if self.page == Page::Devices {
                    self.available_filesystems = storage::available_filesystems();
                    return Task::batch([self.load_devices(), unfocus_all()]);
                }
                return Task::batch([self.reload(), unfocus_all()]);
            }
            Message::DirectoryChanged => {
                // Eventos gerados pelas próprias operações (cópia, criação,
                // compactação etc.) não devem disparar um segundo reload.
                if self.fs_busy
                    || self.ops_busy()
                    || self.archive_busy.is_some()
                    || self.appimage_busy.is_some()
                    || self.watch_suppressed()
                {
                    return Task::none();
                }
                if self.loading {
                    self.pending_reload = true;
                    return Task::none();
                }
                return self.reload();
            }
            Message::Loaded {
                revision,
                dir,
                result,
            } => {
                if revision != self.load_revision || dir != self.current_dir {
                    return Task::none();
                }
                self.loading = false;
                let mut followups = Vec::new();
                match result {
                    Ok(entries) => {
                        self.entries = entries;
                        self.load_error = None;
                        self.rebuild_entry_index();
                        self.rebuild_sorted();
                        self.retain_visible_selection();
                        if self.pending_reload {
                            self.pending_reload = false;
                            followups.push(self.reload());
                            return Task::batch(followups);
                        }
                        if self.pending_scroll {
                            self.pending_scroll = false;
                            followups.push(self.scroll_to_selection());
                            return Task::batch(followups);
                        }
                    }
                    Err(err) => {
                        self.pending_reload = false;
                        self.pending_scroll = false;
                        if self.entries.is_empty() {
                            self.entries.clear();
                            self.sorted.clear();
                            self.visible.clear();
                            self.entry_index.clear();
                            self.visible_pos.clear();
                            self.selection.clear();
                            self.anchor = None;
                            self.cursor = None;
                            self.load_error = Some(err);
                        } else {
                            // Mantém a listagem anterior visível em erros
                            // transitórios (ex.: mídia removida por instantes).
                            self.status = Some(StatusMessage::error(err));
                        }
                    }
                }
            }
            Message::AppearanceChanged => {
                let appearance = RdeConfig::load();
                self.theme = RdeTheme::from_tokens(ThemeTokens::load_for(appearance.theme_mode));
            }

            Message::LocationEditStart => {
                self.location_edit = Some(self.current_dir.display().to_string());
                self.status = None;
                return focus_input(LOCATION_INPUT_ID);
            }
            Message::LocationInput(value) => {
                if let Some(text) = &mut self.location_edit {
                    *text = value;
                }
            }
            Message::LocationSubmit => {
                let Some(text) = self.location_edit.clone() else {
                    return Task::none();
                };
                let base = self.current_dir.clone();
                return Task::perform(
                    async move { fs::resolve_target(&base, &text) },
                    Message::LocationResolved,
                );
            }
            Message::LocationResolved(result) => match result {
                Ok((dir, select)) => {
                    self.location_edit = None;
                    self.status = None;
                    return self.navigate(dir, true, select);
                }
                Err(err) => {
                    self.status = Some(StatusMessage::error(err));
                }
            },
            Message::LocationCancel => {
                self.location_edit = None;
                self.status = None;
            }
            Message::SearchInput(value) => {
                self.query = value;
                self.status = None;
                self.rebuild_visible();
                self.retain_visible_selection();
                return self.reset_scroll();
            }
            Message::SearchClear => {
                self.query.clear();
                self.status = None;
                self.rebuild_visible();
                self.retain_visible_selection();
                return self.reset_scroll();
            }

            Message::EntryClicked(path) => {
                self.status = None;
                return Task::batch([self.click_entry(path), unfocus_all()]);
            }
            Message::ContextMenuOpen { path, position } => {
                self.status = None;
                self.last_click = None;
                if let Some(path) = path {
                    if !self.selection.contains(&path) {
                        self.selection.clear();
                        self.selection.insert(path.clone());
                    }
                    self.anchor = Some(path.clone());
                    self.cursor = Some(path.clone());
                    self.context_menu = Some(ContextMenu {
                        target: Some(path),
                        position,
                    });
                } else {
                    self.context_menu = Some(ContextMenu {
                        target: None,
                        position,
                    });
                }
                return unfocus_all();
            }
            Message::ContextMenuClose => {
                self.context_menu = None;
            }
            Message::Noop => {}
            Message::SelectAll => {
                self.select_all_visible();
            }
            Message::ActivateSelection => {
                return Task::batch([self.activate_selection(), unfocus_all()]);
            }
            Message::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers;
            }
            Message::KeyPressed {
                key,
                modifiers,
                repeat,
            } => {
                return self.handle_key(key, modifiers, repeat);
            }
            Message::Scrolled {
                offset_y,
                viewport_height,
                viewport_width,
            } => {
                self.scroll_offset_y = offset_y;
                self.scroll_viewport_height = viewport_height;
                self.scroll_viewport_width = viewport_width;
            }
            Message::WindowResized(size) => {
                self.window_size = size;
                // Métricas do scrollable podem ter mudado sem evento de
                // rolagem; voltamos às estimativas até o próximo on_scroll.
                self.scroll_viewport_height = 0.0;
                self.scroll_viewport_width = 0.0;
            }

            Message::SetViewMode(mode) => {
                if self.config.view_mode != mode {
                    self.config.view_mode = mode;
                    return Task::batch([self.save_config(), self.reset_scroll(), unfocus_all()]);
                }
            }
            Message::ToggleHidden => {
                let task = self.toggle_hidden();
                return Task::batch([task, unfocus_all()]);
            }
            Message::SetSort(key) => {
                if self.config.sort_key == key {
                    self.config.sort_ascending = !self.config.sort_ascending;
                } else {
                    self.config.sort_key = key;
                    self.config.sort_ascending = true;
                }
                self.rebuild_sorted();
                return Task::batch([self.save_config(), self.reset_scroll(), unfocus_all()]);
            }

            Message::NewFolderStart => {
                return self.open_new_folder_dialog();
            }
            Message::RenameStart => {
                return self.open_rename_dialog();
            }
            Message::DeleteStart => {
                return self.open_delete_dialog();
            }
            Message::DialogInput(value) => {
                if let Some(dialog) = &mut self.dialog {
                    match dialog {
                        Dialog::NewFolder { name, error } | Dialog::Rename { name, error, .. } => {
                            *name = value;
                            *error = None;
                        }
                        Dialog::Format { label, error, .. } => {
                            *label = value;
                            *error = None;
                        }
                        Dialog::Elevate {
                            password, error, ..
                        } => {
                            password.zeroize();
                            *password = value;
                            *error = None;
                        }
                        Dialog::Compress { name, error, .. } => {
                            *name = value;
                            *error = None;
                        }
                        Dialog::Delete { .. } => {}
                    }
                }
            }
            Message::DialogSubmit => {
                return self.submit_dialog();
            }
            Message::DialogCancel => {
                if let Some(Dialog::Elevate { mut password, .. }) = self.dialog.take() {
                    password.zeroize();
                }
                self.status = None;
            }

            Message::CopySelection => {
                return Task::batch([self.copy_selection(false), unfocus_all()]);
            }
            Message::CutSelection => {
                return Task::batch([self.copy_selection(true), unfocus_all()]);
            }
            Message::Paste => {
                return Task::batch([self.paste_clipboard(), unfocus_all()]);
            }

            Message::FolderCreated(result) => {
                self.fs_busy = false;
                match result {
                    Ok(path) => {
                        let name = file_name_of(&path);
                        self.status =
                            Some(StatusMessage::success(format!("Pasta “{name}” criada.")));
                        self.selection.clear();
                        self.selection.insert(path.clone());
                        self.anchor = Some(path.clone());
                        self.cursor = Some(path);
                        self.pending_scroll = true;
                        self.suppress_watch();
                        return self.reload();
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err));
                    }
                }
            }
            Message::Renamed { result } => {
                self.fs_busy = false;
                match result {
                    Ok(path) => {
                        let name = file_name_of(&path);
                        self.status =
                            Some(StatusMessage::success(format!("Renomeado para “{name}”.")));
                        self.selection.clear();
                        self.selection.insert(path.clone());
                        self.anchor = Some(path.clone());
                        self.cursor = Some(path);
                        self.pending_scroll = true;
                        self.suppress_watch();
                        return self.reload();
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err));
                    }
                }
            }
            Message::Deleted { paths, result } => {
                self.fs_busy = false;
                let count = paths.len();
                match result {
                    Ok(()) => {
                        self.status = Some(StatusMessage::success(format!(
                            "{count} {} movido(s) para a lixeira.",
                            items_word(count)
                        )));
                        self.selection.clear();
                        self.anchor = None;
                        self.cursor = None;
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err));
                    }
                }
                // A lixeira pode ter sido criada mesmo em falha parcial.
                self.user_places = fs::user_places();
                self.suppress_watch();
                return self.reload();
            }
            Message::Operation(event) => match event {
                OpEvent::Started {
                    id,
                    dest,
                    cut,
                    items,
                } => {
                    self.pending_ops.retain(|queued| *queued != id);
                    self.active_op = Some(ActiveOperation {
                        id,
                        dest,
                        cut,
                        current_name: String::new(),
                        done_items: 0,
                        total_items: items,
                        done_bytes: 0,
                        total_bytes: 0,
                        preparing: true,
                    });
                }
                OpEvent::Progress(OperationProgress {
                    id,
                    current_name,
                    done_items,
                    total_items,
                    done_bytes,
                    total_bytes,
                }) => {
                    if let Some(active) = &mut self.active_op
                        && active.id == id
                    {
                        active.preparing = total_bytes == 0 && total_items > 0 && done_items == 0;
                        active.current_name = current_name;
                        active.done_items = done_items;
                        active.total_items = total_items;
                        active.done_bytes = done_bytes;
                        active.total_bytes = total_bytes;
                    }
                }
                OpEvent::Finished { id, result } => {
                    self.pending_ops.retain(|queued| *queued != id);
                    let cut = self
                        .active_op
                        .as_ref()
                        .filter(|active| active.id == id)
                        .is_some_and(|active| active.cut);
                    if self
                        .active_op
                        .as_ref()
                        .is_some_and(|active| active.id == id)
                    {
                        self.active_op = None;
                    }
                    match result {
                        Ok(created) if created.is_empty() => {
                            self.status = Some(StatusMessage::info("Nada foi colado."));
                        }
                        Ok(created) => {
                            let count = created.len();
                            let verb = if cut { "movido(s)" } else { "copiado(s)" };
                            self.status = Some(StatusMessage::success(format!(
                                "{count} {} {verb}.",
                                items_word(count)
                            )));
                            // Só seleciona os itens criados se eles estão na
                            // pasta aberta agora (o usuário pode ter navegado
                            // enquanto a fila rodava).
                            if created
                                .iter()
                                .any(|path| path.parent() == Some(self.current_dir.as_path()))
                            {
                                self.selection = created.iter().cloned().collect();
                                self.anchor = created.first().cloned();
                                self.cursor = created.first().cloned();
                                self.pending_scroll = true;
                            }
                        }
                        Err(err) => {
                            self.status = Some(StatusMessage::error(err));
                        }
                    }
                    self.suppress_watch();
                    return self.reload();
                }
            },
            Message::ConfigSaved(result) => {
                if let Err(err) = result {
                    tracing::warn!(%err, "não foi possível salvar as preferências");
                    self.status = Some(StatusMessage::error(format!(
                        "Não foi possível salvar as preferências: {err}"
                    )));
                }
            }
            Message::DismissStatus => {
                self.status = None;
            }

            Message::DevicesOpen => {
                return self.open_devices();
            }
            Message::DevicesClose => {
                self.page = Page::Files;
                self.status = None;
                return unfocus_all();
            }
            Message::DevicesRefresh => {
                self.status = None;
                self.available_filesystems = storage::available_filesystems();
                return Task::batch([self.load_devices(), unfocus_all()]);
            }
            Message::DevicesChanged => {
                return self.load_devices();
            }
            Message::DevicesLoaded { revision, result } => {
                if revision != self.devices_revision {
                    return Task::none();
                }
                self.devices_loading = false;
                match result {
                    Ok(snapshot) => {
                        self.devices = snapshot;
                        self.devices_error = None;
                        self.available_filesystems = storage::available_filesystems();
                    }
                    Err(err) => {
                        self.devices_error = Some(err);
                    }
                }
            }
            Message::DeviceMount(path) => {
                let Some(volume) = self.devices.find_volume(&path).cloned() else {
                    self.status = Some(StatusMessage::error(
                        "O dispositivo não está mais disponível.",
                    ));
                    return self.load_devices();
                };
                self.status = None;
                return self.start_mount(volume, None);
            }
            Message::DeviceUnmount(path) => {
                let Some(volume) = self.devices.find_volume(&path).cloned() else {
                    self.status = Some(StatusMessage::error(
                        "O dispositivo não está mais disponível.",
                    ));
                    return self.load_devices();
                };
                self.status = None;
                return self.start_unmount(volume, None);
            }
            Message::DeviceFormatStart(path) => {
                let Some(volume) = self.devices.find_volume(&path).cloned() else {
                    self.status = Some(StatusMessage::error(
                        "O dispositivo não está mais disponível.",
                    ));
                    return self.load_devices();
                };
                return self.open_format_dialog(volume);
            }
            Message::DeviceFormatFilesystem(filesystem) => {
                if let Some(Dialog::Format {
                    filesystem: selected,
                    label,
                    error,
                    ..
                }) = &mut self.dialog
                {
                    *selected = filesystem;
                    let max = filesystem.max_label_chars();
                    if label.chars().count() > max {
                        *label = label.chars().take(max).collect();
                    }
                    *error = None;
                }
            }
            Message::DeviceMountResult { volume, result } => {
                if self.device_busy.as_deref() == Some(volume.path.as_path()) {
                    self.device_busy = None;
                    self.device_op = None;
                }
                match result {
                    Ok(mountpoint) => {
                        self.status = Some(StatusMessage::success(format!(
                            "“{}” montado em {}.",
                            volume.title(),
                            mountpoint.display()
                        )));
                    }
                    Err(err) if err.needs_password => {
                        self.status = None;
                        return Task::batch([
                            self.open_elevate(PendingDeviceOp::Mount(volume), Some(err.message)),
                            self.load_devices(),
                        ]);
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err.message));
                    }
                }
                return self.load_devices();
            }
            Message::DeviceUnmountResult { volume, result } => {
                if self.device_busy.as_deref() == Some(volume.path.as_path()) {
                    self.device_busy = None;
                    self.device_op = None;
                }
                let mut tasks = Vec::new();
                match result {
                    Ok(()) => {
                        self.status = Some(StatusMessage::success(format!(
                            "“{}” desmontado com segurança.",
                            volume.title()
                        )));
                        if volume
                            .mount_points
                            .iter()
                            .any(|mount| self.current_dir.starts_with(mount))
                        {
                            self.reset_files_to_home();
                            tasks.push(self.reload());
                        }
                    }
                    Err(err) if err.needs_password => {
                        self.status = None;
                        tasks.push(self.load_devices());
                        let elevate =
                            self.open_elevate(PendingDeviceOp::Unmount(volume), Some(err.message));
                        tasks.push(elevate);
                        return Task::batch(tasks);
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err.message));
                    }
                }
                tasks.insert(0, self.load_devices());
                return Task::batch(tasks);
            }
            Message::DeviceFormatResult {
                target,
                filesystem,
                label,
                result,
            } => {
                if self.device_busy.as_deref() == Some(target.path.as_path()) {
                    self.device_busy = None;
                    self.device_op = None;
                }
                match result {
                    Ok(()) => {
                        let name = if label.trim().is_empty() {
                            target.name.clone()
                        } else {
                            format!("{} ({})", target.title(), label.trim())
                        };
                        self.status = Some(StatusMessage::success(format!(
                            "{name} formatado como {}.",
                            filesystem.label()
                        )));
                        self.dialog = None;
                        return self.load_devices();
                    }
                    Err(err) if err.needs_password => {
                        self.status = None;
                        let pending = PendingDeviceOp::Format {
                            target,
                            filesystem,
                            label,
                        };
                        return Task::batch([
                            self.open_elevate(pending, Some(err.message)),
                            self.load_devices(),
                        ]);
                    }
                    Err(err) => {
                        self.status = None;
                        self.dialog = Some(Dialog::Format {
                            target,
                            filesystem,
                            label,
                            error: Some(err.message),
                        });
                        return Task::batch([
                            self.load_devices(),
                            focus_input(FORMAT_LABEL_INPUT_ID),
                        ]);
                    }
                }
            }

            Message::AppImageRun(path) => {
                return self.start_appimage_run(path);
            }
            Message::AppImageLaunched { path, result } => {
                if self.appimage_busy.as_deref() == Some(path.as_path()) {
                    self.appimage_busy = None;
                }
                match result {
                    Ok(()) => {
                        self.status = Some(StatusMessage::success(format!(
                            "“{}” iniciado.",
                            file_name_of(&path)
                        )));
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err));
                    }
                }
            }
            Message::AppImageInstall(path) => {
                return self.start_appimage_install(path);
            }
            Message::AppImageInstalled { path, result } => {
                if self.appimage_busy.as_deref() == Some(path.as_path()) {
                    self.appimage_busy = None;
                }
                match result {
                    Ok(installed) => {
                        self.status = Some(StatusMessage::success(format!(
                            "“{}” instalado no sistema. Já aparece no Launchpad.",
                            installed.name
                        )));
                        // A instalação extrai e guarda o ícone em cache; recarrega
                        // a pasta de origem para exibi-lo.
                        if path.parent() == Some(self.current_dir.as_path()) {
                            return self.reload();
                        }
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err));
                    }
                }
            }
            Message::ExtractArchive(path) => {
                return self.start_extract_archive(path);
            }
            Message::ArchiveExtracted {
                archive,
                dest,
                result,
            } => {
                if self.archive_busy.as_deref() == Some(archive.as_path()) {
                    self.archive_busy = None;
                }
                match result {
                    Ok(()) => {
                        self.status = Some(StatusMessage::success(format!(
                            "Conteúdo extraído em “{}”.",
                            file_name_of(&dest)
                        )));
                        self.selection.clear();
                        self.selection.insert(dest.clone());
                        self.anchor = Some(dest.clone());
                        self.cursor = Some(dest);
                        self.pending_scroll = true;
                        self.suppress_watch();
                        return self.reload();
                    }
                    Err(err) => {
                        self.status = Some(StatusMessage::error(err));
                    }
                }
            }
            Message::CompressStart => {
                return self.open_compress_dialog();
            }
            Message::CompressFormat(format) => {
                if let Some(Dialog::Compress {
                    format: selected,
                    level,
                    error,
                    ..
                }) = &mut self.dialog
                {
                    *selected = format;
                    *level = (*level).clamp(format.min_level(), format.max_level());
                    *error = None;
                }
            }
            Message::CompressLevel(level) => {
                if let Some(Dialog::Compress {
                    level: selected,
                    error,
                    ..
                }) = &mut self.dialog
                {
                    *selected = level.clamp(1, 9);
                    *error = None;
                }
            }
            Message::ArchiveCompressed {
                dest,
                paths,
                name,
                format,
                level,
                result,
            } => {
                if self.archive_busy.as_deref() == Some(dest.as_path()) {
                    self.archive_busy = None;
                }
                match result {
                    Ok(()) => {
                        self.status = Some(StatusMessage::success(format!(
                            "Arquivo “{}” criado.",
                            file_name_of(&dest)
                        )));
                        self.selection.clear();
                        self.selection.insert(dest.clone());
                        self.anchor = Some(dest.clone());
                        self.cursor = Some(dest);
                        self.pending_scroll = true;
                        self.suppress_watch();
                        return self.reload();
                    }
                    Err(err) => {
                        self.status = None;
                        self.dialog = Some(Dialog::Compress {
                            paths,
                            name,
                            format,
                            level,
                            error: Some(err),
                        });
                        return focus_input(COMPRESS_NAME_INPUT_ID);
                    }
                }
            }
        }
        Task::none()
    }

    fn start_appimage_run(&mut self, path: PathBuf) -> Task<Message> {
        if self.appimage_busy.is_some() || self.archive_busy.is_some() || self.fs_busy {
            return Task::none();
        }
        self.appimage_busy = Some(path.clone());
        self.status = Some(StatusMessage::info(format!(
            "Preparando e abrindo “{}”…",
            file_name_of(&path)
        )));
        let task_path = path.clone();
        Task::perform(
            async move { appimage::launch_appimage(&task_path) },
            move |result| Message::AppImageLaunched {
                path: path.clone(),
                result,
            },
        )
    }

    fn start_appimage_install(&mut self, path: PathBuf) -> Task<Message> {
        if self.appimage_busy.is_some() || self.archive_busy.is_some() || self.fs_busy {
            return Task::none();
        }
        self.appimage_busy = Some(path.clone());
        self.status = Some(StatusMessage::info(format!(
            "Instalando “{}” no sistema…",
            file_name_of(&path)
        )));
        let task_path = path.clone();
        Task::perform(
            async move { appimage::install_appimage(&task_path) },
            move |result| Message::AppImageInstalled {
                path: path.clone(),
                result,
            },
        )
    }

    fn start_extract_archive(&mut self, path: PathBuf) -> Task<Message> {
        if self.archive_busy.is_some() || self.appimage_busy.is_some() || self.fs_busy {
            return Task::none();
        }
        if archive::detect(&path).is_none() {
            self.status = Some(StatusMessage::error(format!(
                "Formato de arquivo não suportado para extração: {}",
                file_name_of(&path)
            )));
            return Task::none();
        }
        let parent = path.parent().unwrap_or(&self.current_dir).to_path_buf();
        let dest = archive::unique_extract_dir(&parent, &path);
        self.archive_busy = Some(path.clone());
        self.status = Some(StatusMessage::info(format!(
            "Extraindo “{}”…",
            file_name_of(&path)
        )));
        let archive_path = path.clone();
        let dest_task = dest.clone();
        Task::perform(
            async move { archive::extract_archive(&archive_path, &dest_task) },
            move |result| Message::ArchiveExtracted {
                archive: path.clone(),
                dest: dest.clone(),
                result,
            },
        )
    }

    fn open_compress_dialog(&mut self) -> Task<Message> {
        if self.dialog.is_some() || self.location_edit.is_some() || self.fs_busy {
            return Task::none();
        }
        if self.appimage_busy.is_some() || self.archive_busy.is_some() {
            return Task::none();
        }
        let paths = fs::prune_nested(self.selection.iter().cloned());
        if paths.is_empty() {
            return Task::none();
        }
        let format = ArchiveFormat::TarGz;
        let raw_base = if paths.len() == 1 {
            paths[0]
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "arquivo".to_string())
        } else {
            self.current_dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "arquivo".to_string())
        };
        let extension = format.extension();
        let name = unique_archive_base(&self.current_dir, &raw_base, extension);
        self.status = None;
        self.dialog = Some(Dialog::Compress {
            paths,
            name,
            format,
            level: 6,
            error: None,
        });
        focus_input(COMPRESS_NAME_INPUT_ID)
    }

    fn load_devices(&mut self) -> Task<Message> {
        self.devices_revision += 1;
        let revision = self.devices_revision;
        self.devices_loading = true;
        Task::perform(async { storage::list_devices() }, move |result| {
            Message::DevicesLoaded { revision, result }
        })
    }

    fn open_devices(&mut self) -> Task<Message> {
        self.page = Page::Devices;
        self.status = None;
        self.available_filesystems = storage::available_filesystems();
        Task::batch([self.load_devices(), unfocus_all()])
    }

    fn open_format_dialog(&mut self, volume: VolumeInfo) -> Task<Message> {
        if self.dialog.is_some() || self.device_busy.is_some() {
            return Task::none();
        }
        if volume.system {
            self.status = Some(StatusMessage::error(
                "Este volume faz parte do sistema e não pode ser formatado por aqui.",
            ));
            return Task::none();
        }
        if volume.read_only {
            self.status = Some(StatusMessage::error(
                "O dispositivo está marcado como somente leitura.",
            ));
            return Task::none();
        }
        if self.available_filesystems.is_empty() {
            self.status = Some(StatusMessage::error(
                "Nenhuma ferramenta mkfs.* foi encontrada; instale dosfstools, exfatprogs, ntfs-3g ou btrfs-progs.",
            ));
            return Task::none();
        }

        let existing = volume.fs_type.as_deref().map(|fs| match fs {
            "ext4" => Filesystem::Ext4,
            "exfat" => Filesystem::Exfat,
            "ntfs" | "ntfs3" => Filesystem::Ntfs,
            "vfat" => Filesystem::Vfat,
            "btrfs" => Filesystem::Btrfs,
            _ => Filesystem::Ext4,
        });
        let filesystem = existing
            .filter(|fs| self.available_filesystems.contains(fs))
            .unwrap_or(self.available_filesystems[0]);
        let raw_label = volume.label.as_deref().unwrap_or("").trim();
        let cleaned: String = raw_label
            .chars()
            .map(|ch| {
                if ch == '/' || ch == '\0' || ch.is_control() {
                    '_'
                } else {
                    ch
                }
            })
            .take(filesystem.max_label_chars())
            .collect();
        self.status = None;
        self.dialog = Some(Dialog::Format {
            target: volume,
            filesystem,
            label: cleaned,
            error: None,
        });
        focus_input(FORMAT_LABEL_INPUT_ID)
    }

    fn open_elevate(&mut self, pending: PendingDeviceOp, error: Option<String>) -> Task<Message> {
        self.dialog = Some(Dialog::Elevate {
            pending,
            password: String::new(),
            error,
        });
        focus_input(ELEVATE_PASSWORD_INPUT_ID)
    }

    fn start_mount(&mut self, volume: VolumeInfo, password: Option<String>) -> Task<Message> {
        if self.device_busy.is_some() {
            self.status = Some(StatusMessage::info(
                "Aguarde a operação de dispositivo em andamento.",
            ));
            return Task::none();
        }
        self.device_busy = Some(volume.path.clone());
        self.device_op = Some(DeviceOpKind::Mount);
        self.status = Some(StatusMessage::info(format!(
            "Montando “{}”…",
            volume.title()
        )));
        let volume_info = volume.clone();
        let volume_msg = volume;
        Task::perform(
            async move {
                let mut password = password;
                let result = storage::mount_volume(&volume_info, password.as_deref());
                if let Some(password) = password.as_mut() {
                    password.zeroize();
                }
                result
            },
            move |result| Message::DeviceMountResult {
                volume: volume_msg,
                result,
            },
        )
    }

    fn start_unmount(&mut self, volume: VolumeInfo, password: Option<String>) -> Task<Message> {
        if self.device_busy.is_some() {
            self.status = Some(StatusMessage::info(
                "Aguarde a operação de dispositivo em andamento.",
            ));
            return Task::none();
        }
        self.device_busy = Some(volume.path.clone());
        self.device_op = Some(DeviceOpKind::Unmount);
        self.status = Some(StatusMessage::info(format!(
            "Desmontando “{}”…",
            volume.title()
        )));
        let volume_info = volume.clone();
        let volume_msg = volume;
        Task::perform(
            async move {
                let mut password = password;
                let result = storage::unmount_volume(&volume_info, password.as_deref());
                if let Some(password) = password.as_mut() {
                    password.zeroize();
                }
                result
            },
            move |result| Message::DeviceUnmountResult {
                volume: volume_msg,
                result,
            },
        )
    }

    fn start_format(
        &mut self,
        target: VolumeInfo,
        filesystem: Filesystem,
        label: String,
        password: Option<String>,
    ) -> Task<Message> {
        if self.device_busy.is_some() {
            self.status = Some(StatusMessage::info(
                "Aguarde a operação de dispositivo em andamento.",
            ));
            return Task::none();
        }
        self.device_busy = Some(target.path.clone());
        self.device_op = Some(DeviceOpKind::Format);
        self.status = Some(StatusMessage::info(format!(
            "Formatando “{}” como {}…",
            target.title(),
            filesystem.label()
        )));
        let target_info = target.clone();
        let target_msg = target;
        let label_info = label.clone();
        let label_msg = label;
        Task::perform(
            async move {
                let mut password = password;
                let result = storage::format_volume(
                    &target_info,
                    filesystem,
                    &label_info,
                    password.as_deref(),
                );
                if let Some(password) = password.as_mut() {
                    password.zeroize();
                }
                result
            },
            move |result| Message::DeviceFormatResult {
                target: target_msg,
                filesystem,
                label: label_msg,
                result,
            },
        )
    }

    /// Volta o estado de arquivos para a pasta inicial sem mudar de página.
    fn reset_files_to_home(&mut self) {
        let home = fs::default_dir();
        self.current_dir = home.clone();
        self.entries.clear();
        self.sorted.clear();
        self.visible.clear();
        self.entry_index.clear();
        self.visible_pos.clear();
        self.selection.clear();
        self.anchor = None;
        self.cursor = None;
        self.last_click = None;
        self.query.clear();
        self.location_edit = None;
        self.load_error = None;
        self.history = vec![home];
        self.history_index = 0;
        self.pending_reload = false;
        self.pending_scroll = false;
    }

    fn reload(&mut self) -> Task<Message> {
        self.load_revision += 1;
        self.pending_reload = false;
        let revision = self.load_revision;
        let dir = self.current_dir.clone();
        let requested = dir.clone();
        self.loading = true;
        Task::perform(
            async move { fs::read_directory(&requested) },
            move |result| Message::Loaded {
                revision,
                dir: dir.clone(),
                result,
            },
        )
    }

    fn rebuild_entry_index(&mut self) {
        self.entry_index.clear();
        self.entry_index.reserve(self.entries.len());
        for (index, entry) in self.entries.iter().enumerate() {
            self.entry_index.insert(entry.path.clone(), index);
        }
    }

    fn rebuild_sorted(&mut self) {
        self.sorted = fs::sorted_indices(
            &self.entries,
            self.config.sort_key,
            self.config.sort_ascending,
        );
        self.rebuild_visible();
    }

    fn rebuild_visible(&mut self) {
        self.visible = fs::visible_indices_from_sorted(
            &self.entries,
            &self.sorted,
            self.config.show_hidden,
            &self.query,
        );
        self.visible_pos.clear();
        self.visible_pos.reserve(self.visible.len());
        for (position, &index) in self.visible.iter().enumerate() {
            if let Some(entry) = self.entries.get(index) {
                self.visible_pos.insert(entry.path.clone(), position);
            }
        }
    }

    /// Mantém seleção/anchor/cursor apenas em itens que continuam visíveis
    /// (ex.: ao ocultar arquivos ocultos ou após reload externo).
    fn retain_visible_selection(&mut self) {
        self.selection
            .retain(|path| self.visible_pos.contains_key(path.as_path()));

        let anchor_visible = self
            .anchor
            .as_deref()
            .is_some_and(|path| self.visible_pos.contains_key(path));
        if !anchor_visible {
            self.anchor = self
                .cursor
                .as_deref()
                .filter(|path| self.visible_pos.contains_key(*path))
                .map(Path::to_path_buf)
                .or_else(|| self.selection.iter().next().cloned());
        }
        let cursor_visible = self
            .cursor
            .as_deref()
            .is_some_and(|path| self.visible_pos.contains_key(path));
        if !cursor_visible {
            self.cursor = self
                .anchor
                .as_deref()
                .filter(|path| self.visible_pos.contains_key(*path))
                .map(Path::to_path_buf)
                .or_else(|| self.selection.iter().next().cloned());
        }
        if let Some((path, _)) = &self.last_click
            && !self.visible_pos.contains_key(path)
        {
            self.last_click = None;
        }
    }

    fn visible_position_of(&self, path: &Path) -> Option<usize> {
        self.visible_pos.get(path).copied()
    }

    fn entry_by_path(&self, path: &Path) -> Option<&EntryInfo> {
        self.entry_index
            .get(path)
            .and_then(|&index| self.entries.get(index))
    }

    pub(crate) fn ops_busy(&self) -> bool {
        self.active_op.is_some() || !self.pending_ops.is_empty()
    }

    fn suppress_watch(&mut self) {
        self.suppress_watch_until = Some(Instant::now() + Duration::from_millis(600));
    }

    fn watch_suppressed(&self) -> bool {
        self.suppress_watch_until
            .is_some_and(|until| Instant::now() < until)
    }

    pub(crate) fn viewport_height(&self) -> f32 {
        if self.scroll_viewport_height > 0.0 {
            self.scroll_viewport_height
        } else {
            (self.window_size.height - CHROME_HEIGHT).max(120.0)
        }
    }

    pub(crate) fn viewport_width(&self) -> f32 {
        if self.scroll_viewport_width > 0.0 {
            self.scroll_viewport_width
        } else {
            (self.window_size.width - SIDEBAR_WIDTH).max(280.0)
        }
    }

    pub(crate) fn scroll_offset(&self) -> f32 {
        self.scroll_offset_y
    }

    pub(crate) fn window_size(&self) -> Size {
        self.window_size
    }

    pub(crate) fn grid_columns(&self) -> usize {
        let available = (self.viewport_width() - GRID_PADDING_X).max(GRID_MIN_CELL_WIDTH);
        (((available + GRID_SPACING) / (GRID_MIN_CELL_WIDTH + GRID_SPACING)).ceil() as usize).max(1)
    }

    fn reset_scroll(&mut self) -> Task<Message> {
        self.scroll_offset_y = 0.0;
        scroll_to_y(0.0)
    }

    /// Rola o mínimo necessário para manter o item ativo/selecionado visível.
    fn scroll_to_selection(&mut self) -> Task<Message> {
        let Some(index) = self
            .cursor
            .as_deref()
            .and_then(|path| self.visible_position_of(path))
            .or_else(|| {
                self.selection
                    .iter()
                    .find_map(|path| self.visible_position_of(path))
            })
            .or_else(|| {
                self.anchor
                    .as_deref()
                    .and_then(|path| self.visible_position_of(path))
            })
        else {
            return Task::none();
        };

        let (top, bottom) = match self.config.view_mode {
            ViewMode::List => {
                let top = index as f32 * (LIST_ROW_HEIGHT + LIST_ROW_SPACING);
                (top, top + LIST_ROW_HEIGHT)
            }
            ViewMode::Grid => {
                let columns = self.grid_columns();
                let row = index / columns;
                let top = GRID_PADDING_TOP + row as f32 * (GRID_CELL_HEIGHT + GRID_SPACING);
                (top, top + GRID_CELL_HEIGHT)
            }
        };

        let height = self.viewport_height();
        let current = self.scroll_offset_y;
        let target = if top < current + 2.0 {
            (top - 2.0).max(0.0)
        } else if bottom > current + height - 2.0 {
            (bottom - height).max(0.0)
        } else {
            return Task::none();
        };
        self.scroll_offset_y = target;
        scroll_to_y(target)
    }

    fn navigate(&mut self, path: PathBuf, record: bool, select: Option<PathBuf>) -> Task<Message> {
        let canonical = match path.canonicalize() {
            Ok(path) if path.is_dir() => path,
            _ => {
                self.status = Some(StatusMessage::error(format!(
                    "Pasta não encontrada: {}",
                    path.display()
                )));
                return Task::none();
            }
        };

        self.page = Page::Files;
        self.current_dir = canonical.clone();
        self.entries.clear();
        self.sorted.clear();
        self.visible.clear();
        self.entry_index.clear();
        self.visible_pos.clear();
        self.selection.clear();
        self.anchor = None;
        self.cursor = None;
        self.last_click = None;
        self.query.clear();
        self.load_error = None;
        self.location_edit = None;
        self.dialog = None;
        self.pending_scroll = select.is_some();
        self.scroll_offset_y = 0.0;

        if let Some(path) = select {
            self.selection.insert(path.clone());
            self.anchor = Some(path.clone());
            self.cursor = Some(path);
        }

        if record {
            self.history.truncate(self.history_index + 1);
            if self.history.last() != Some(&canonical) {
                self.history.push(canonical);
            }
            self.history_index = self.history.len() - 1;
        }

        Task::batch([self.reload(), self.reset_scroll(), unfocus_all()])
    }

    fn go_back(&mut self) -> Task<Message> {
        if self.history_index == 0 {
            return Task::none();
        }
        let index = self.history_index - 1;
        let path = self.history[index].clone();
        if path.is_dir() {
            self.history_index = index;
            return self.navigate(path, false, None);
        }
        self.status = Some(StatusMessage::error(format!(
            "A pasta anterior não existe mais: {}",
            path.display()
        )));
        Task::none()
    }

    fn go_forward(&mut self) -> Task<Message> {
        if self.history_index + 1 >= self.history.len() {
            return Task::none();
        }
        let index = self.history_index + 1;
        let path = self.history[index].clone();
        if path.is_dir() {
            self.history_index = index;
            return self.navigate(path, false, None);
        }
        self.status = Some(StatusMessage::error(format!(
            "A próxima pasta não existe mais: {}",
            path.display()
        )));
        Task::none()
    }

    fn go_up(&mut self) -> Task<Message> {
        let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) else {
            return Task::none();
        };
        self.navigate(parent, true, None)
    }

    fn click_entry(&mut self, path: PathBuf) -> Task<Message> {
        let now = Instant::now();
        let is_double = self.last_click.as_ref().is_some_and(|(previous, at)| {
            previous == &path && now.duration_since(*at) <= DOUBLE_CLICK
        });
        self.last_click = if is_double {
            None
        } else {
            Some((path.clone(), now))
        };

        if is_double && self.modifiers == Modifiers::default() {
            return self.activate_path(path);
        }

        if self.modifiers.control() || self.modifiers.logo() {
            if !self.selection.remove(&path) {
                self.selection.insert(path.clone());
            }
            self.anchor = Some(path.clone());
            self.cursor = Some(path);
        } else if self.modifiers.shift() {
            let anchor = self
                .anchor
                .clone()
                .filter(|anchor| self.visible_position_of(anchor).is_some())
                .or_else(|| {
                    self.cursor
                        .clone()
                        .filter(|cursor| self.visible_position_of(cursor).is_some())
                })
                .unwrap_or_else(|| path.clone());
            self.anchor = Some(anchor.clone());
            match (
                self.visible_position_of(&anchor),
                self.visible_position_of(&path),
            ) {
                (Some(start), Some(end)) => {
                    let (low, high) = if start <= end {
                        (start, end)
                    } else {
                        (end, start)
                    };
                    self.selection = self.visible[low..=high]
                        .iter()
                        .filter_map(|&index| self.entries.get(index))
                        .map(|entry| entry.path.clone())
                        .collect();
                }
                _ => {
                    self.selection.clear();
                    self.selection.insert(path.clone());
                }
            }
            self.cursor = Some(path);
        } else {
            self.selection.clear();
            self.selection.insert(path.clone());
            self.anchor = Some(path.clone());
            self.cursor = Some(path);
        }
        Task::none()
    }

    fn activate_path(&mut self, path: PathBuf) -> Task<Message> {
        let (broken_link, is_dir, category, extractable, name) = match self.entry_by_path(&path) {
            Some(entry) => (
                entry.broken_link,
                entry.is_dir,
                entry.category,
                entry.extractable_archive,
                entry.name.clone(),
            ),
            None => (
                false,
                path.is_dir(),
                EntryCategory::Generic,
                false,
                file_name_of(&path),
            ),
        };
        if broken_link {
            self.status = Some(StatusMessage::error(format!(
                "“{name}” é um link quebrado."
            )));
            return Task::none();
        }
        if is_dir {
            return self.navigate(path, true, None);
        }
        match category {
            EntryCategory::AppImage => return self.start_appimage_run(path),
            EntryCategory::Archive if extractable => {
                return self.start_extract_archive(path);
            }
            _ => {}
        }
        match fs::open_with_default(&path) {
            Ok(()) => {
                self.status = Some(StatusMessage::info(format!(
                    "Abrindo “{}”…",
                    file_name_of(&path)
                )));
            }
            Err(err) => {
                self.status = Some(StatusMessage::error(err));
            }
        }
        Task::none()
    }

    fn activate_selection(&mut self) -> Task<Message> {
        if self.selection.len() != 1 {
            return Task::none();
        }
        let path = self.selection.iter().next().cloned().unwrap_or_default();
        if path.as_os_str().is_empty() {
            return Task::none();
        }
        self.activate_path(path)
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers, repeat: bool) -> Task<Message> {
        self.modifiers = modifiers;

        if self.context_menu.is_some() {
            if matches!(key.as_ref(), Key::Named(Named::Escape)) {
                self.context_menu = None;
                return Task::none();
            }
            // Outras teclas fecham o menu e seguem para os atalhos normais.
            self.context_menu = None;
        }

        if self.dialog.is_some() {
            match key.as_ref() {
                Key::Named(Named::Escape) => {
                    if let Some(Dialog::Elevate { mut password, .. }) = self.dialog.take() {
                        password.zeroize();
                    }
                    self.status = None;
                }
                Key::Named(Named::Enter) => return self.submit_dialog(),
                _ => {}
            }
            return Task::none();
        }
        if self.location_edit.is_some() {
            if matches!(key.as_ref(), Key::Named(Named::Escape)) {
                self.location_edit = None;
                self.status = None;
            }
            return Task::none();
        }

        // Segurar uma seta repete a navegação; demais teclas ignoram repeats
        // para não abrir diálogos ou repetir ações destrutivas.
        if repeat
            && !matches!(
                key.as_ref(),
                Key::Named(
                    Named::ArrowUp
                        | Named::ArrowDown
                        | Named::ArrowLeft
                        | Named::ArrowRight
                        | Named::Home
                        | Named::End
                        | Named::PageUp
                        | Named::PageDown
                )
            )
        {
            return Task::none();
        }

        let command = modifiers.control() || modifiers.logo();
        let shift = modifiers.shift();

        if self.page == Page::Devices {
            match key.as_ref() {
                Key::Named(Named::Escape) => {
                    self.page = Page::Files;
                    self.status = None;
                    return unfocus_all();
                }
                Key::Named(Named::F5) => {
                    self.status = None;
                    self.available_filesystems = storage::available_filesystems();
                    return self.load_devices();
                }
                Key::Character(character) if command && character.eq_ignore_ascii_case("d") => {
                    self.page = Page::Files;
                    self.status = None;
                    return unfocus_all();
                }
                _ => {}
            }
            return Task::none();
        }

        match key.as_ref() {
            Key::Named(Named::Escape) => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.status = None;
                    self.rebuild_visible();
                    self.retain_visible_selection();
                    return self.reset_scroll();
                }
                self.selection.clear();
                self.anchor = None;
                self.cursor = None;
            }
            Key::Named(
                named @ (Named::ArrowUp
                | Named::ArrowDown
                | Named::Home
                | Named::End
                | Named::PageUp
                | Named::PageDown),
            ) => {
                self.status = None;
                return self.handle_navigation(&named, shift);
            }
            Key::Named(named @ (Named::ArrowLeft | Named::ArrowRight)) => {
                if modifiers.alt() {
                    self.status = None;
                    return if matches!(named, Named::ArrowLeft) {
                        self.go_back()
                    } else {
                        self.go_forward()
                    };
                }
                return self.handle_navigation(&named, shift);
            }
            Key::Named(Named::Enter) => {
                return Task::batch([self.activate_selection(), unfocus_all()]);
            }
            Key::Named(Named::Backspace) => {
                if self.query.is_empty() {
                    return self.go_up();
                }
            }
            Key::Named(Named::Delete) => {
                return self.open_delete_dialog();
            }
            Key::Named(Named::F2) => return self.open_rename_dialog(),
            Key::Named(Named::F5) => {
                self.status = None;
                return self.reload();
            }
            Key::Character(character) if command => {
                let lower = character.to_lowercase();
                match lower.as_str() {
                    "c" => return self.copy_selection(false),
                    "x" => return self.copy_selection(true),
                    "v" => return self.paste_clipboard(),
                    "a" => self.select_all_visible(),
                    "h" => return self.toggle_hidden(),
                    "l" => {
                        self.location_edit = Some(self.current_dir.display().to_string());
                        self.status = None;
                        return focus_input(LOCATION_INPUT_ID);
                    }
                    "f" => {
                        self.status = None;
                        return focus_input(SEARCH_INPUT_ID);
                    }
                    "n" if shift => return self.open_new_folder_dialog(),
                    "d" => return self.open_devices(),
                    _ => {}
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn handle_navigation(&mut self, named: &Named, extend: bool) -> Task<Message> {
        let len = self.visible.len();
        if len == 0 {
            return Task::none();
        }
        let current = self
            .cursor
            .as_deref()
            .and_then(|path| self.visible_position_of(path))
            .or_else(|| {
                self.selection
                    .iter()
                    .find_map(|path| self.visible_position_of(path))
            })
            .or_else(|| {
                self.anchor
                    .as_deref()
                    .and_then(|path| self.visible_position_of(path))
            });
        let grid = self.config.view_mode == ViewMode::Grid;
        let columns = if grid { self.grid_columns() } else { 1 };
        let page_rows = match self.config.view_mode {
            ViewMode::List => (self.viewport_height() / (LIST_ROW_HEIGHT + LIST_ROW_SPACING))
                .floor()
                .max(1.0) as usize,
            ViewMode::Grid => {
                let rows = (self.viewport_height() / (GRID_CELL_HEIGHT + GRID_SPACING))
                    .floor()
                    .max(1.0) as usize;
                rows.saturating_mul(columns)
            }
        };

        let target = match named {
            Named::ArrowUp => match current {
                Some(index) => index.saturating_sub(if grid { columns } else { 1 }),
                None => len - 1,
            },
            Named::ArrowDown => match current {
                Some(index) => (index + if grid { columns } else { 1 }).min(len - 1),
                None => 0,
            },
            Named::ArrowLeft if grid => match current {
                Some(index) => index.saturating_sub(1),
                None => len - 1,
            },
            Named::ArrowRight if grid => match current {
                Some(index) => (index + 1).min(len - 1),
                None => 0,
            },
            Named::ArrowLeft | Named::ArrowRight => return Task::none(),
            Named::Home => 0,
            Named::End => len - 1,
            Named::PageUp => match current {
                Some(index) => index.saturating_sub(page_rows),
                None => len - 1,
            },
            Named::PageDown => match current {
                Some(index) => (index + page_rows).min(len - 1),
                None => 0,
            },
            _ => return Task::none(),
        };
        self.move_selection_to(target, extend)
    }

    fn move_selection_to(&mut self, index: usize, extend: bool) -> Task<Message> {
        let len = self.visible.len();
        if len == 0 {
            return Task::none();
        }
        let index = index.min(len - 1);
        let Some(path) = self
            .visible
            .get(index)
            .and_then(|&entry_index| self.entries.get(entry_index))
            .map(|entry| entry.path.clone())
        else {
            return Task::none();
        };

        if extend {
            let anchor = self
                .anchor
                .clone()
                .filter(|anchor| self.visible_position_of(anchor).is_some())
                .or_else(|| {
                    self.cursor
                        .clone()
                        .filter(|cursor| self.visible_position_of(cursor).is_some())
                })
                .unwrap_or_else(|| path.clone());
            self.anchor = Some(anchor.clone());
            let start = self.visible_position_of(&anchor).unwrap_or(index);
            let (low, high) = if start <= index {
                (start, index)
            } else {
                (index, start)
            };
            let selection: HashSet<PathBuf> = self.visible[low..=high]
                .iter()
                .filter_map(|&entry_index| self.entries.get(entry_index))
                .map(|entry| entry.path.clone())
                .collect();
            self.selection = selection;
            self.cursor = Some(path);
        } else {
            self.selection.clear();
            self.selection.insert(path.clone());
            self.anchor = Some(path.clone());
            self.cursor = Some(path);
        }
        self.scroll_to_selection()
    }

    fn select_all_visible(&mut self) {
        let first = self
            .visible
            .first()
            .and_then(|&index| self.entries.get(index))
            .map(|entry| entry.path.clone());
        self.selection = self
            .visible
            .iter()
            .filter_map(|&index| self.entries.get(index))
            .map(|entry| entry.path.clone())
            .collect();
        self.anchor = first.clone();
        self.cursor = first;
    }

    fn toggle_hidden(&mut self) -> Task<Message> {
        self.config.show_hidden = !self.config.show_hidden;
        self.status = None;
        self.rebuild_visible();
        self.retain_visible_selection();
        Task::batch([self.save_config(), self.reset_scroll()])
    }

    fn open_new_folder_dialog(&mut self) -> Task<Message> {
        if self.dialog.is_some() || self.location_edit.is_some() || self.fs_busy {
            return Task::none();
        }
        self.status = None;
        let name = fs::suggest_folder_name(&self.current_dir);
        self.dialog = Some(Dialog::NewFolder { name, error: None });
        focus_input(NEW_FOLDER_INPUT_ID)
    }

    fn open_rename_dialog(&mut self) -> Task<Message> {
        if self.dialog.is_some() || self.location_edit.is_some() || self.fs_busy {
            return Task::none();
        }
        if self.selection.len() != 1 {
            return Task::none();
        }
        let Some(target) = self.selection.iter().next().cloned() else {
            return Task::none();
        };
        self.status = None;
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.dialog = Some(Dialog::Rename {
            target,
            name,
            error: None,
        });
        focus_input(RENAME_INPUT_ID)
    }

    fn open_delete_dialog(&mut self) -> Task<Message> {
        if self.dialog.is_some()
            || self.location_edit.is_some()
            || self.selection.is_empty()
            || self.fs_busy
        {
            return Task::none();
        }
        self.status = None;
        let targets = fs::prune_nested(self.selection.iter().cloned());
        self.dialog = Some(Dialog::Delete { targets });
        unfocus_all()
    }

    fn submit_dialog(&mut self) -> Task<Message> {
        let Some(dialog) = self.dialog.take() else {
            return Task::none();
        };
        match dialog {
            Dialog::NewFolder { name, error: _ } => {
                let name = name.trim().to_string();
                if let Err(err) = fs::validate_name(&name) {
                    self.dialog = Some(Dialog::NewFolder {
                        name,
                        error: Some(err),
                    });
                    return focus_input(NEW_FOLDER_INPUT_ID);
                }
                let parent = self.current_dir.clone();
                self.fs_busy = true;
                Task::perform(
                    async move { fs::create_folder(&parent, &name) },
                    Message::FolderCreated,
                )
            }
            Dialog::Rename {
                target,
                name,
                error: _,
            } => {
                let name = name.trim().to_string();
                if let Err(err) = fs::validate_name(&name) {
                    self.dialog = Some(Dialog::Rename {
                        target,
                        name,
                        error: Some(err),
                    });
                    return focus_input(RENAME_INPUT_ID);
                }
                let same_name = target
                    .file_name()
                    .is_some_and(|current| current == name.as_str());
                if same_name {
                    return Task::none();
                }
                self.fs_busy = true;
                Task::perform(async move { fs::rename_entry(&target, &name) }, |result| {
                    Message::Renamed { result }
                })
            }
            Dialog::Delete { targets } => {
                self.status = Some(StatusMessage::info("Movendo para a lixeira…"));
                self.fs_busy = true;
                let paths = targets.clone();
                Task::perform(async move { fs::move_to_trash(&targets) }, move |result| {
                    Message::Deleted { paths, result }
                })
            }
            Dialog::Format {
                target,
                filesystem,
                label,
                error: _,
            } => {
                let label = label.trim().to_string();
                if let Err(err) = storage::validate_label(filesystem, &label) {
                    self.dialog = Some(Dialog::Format {
                        target,
                        filesystem,
                        label,
                        error: Some(err),
                    });
                    return focus_input(FORMAT_LABEL_INPUT_ID);
                }
                self.dialog = None;
                self.start_format(target, filesystem, label, None)
            }
            Dialog::Elevate {
                pending,
                password,
                error: _,
            } => {
                if password.is_empty() {
                    self.dialog = Some(Dialog::Elevate {
                        pending,
                        password,
                        error: Some("Digite a senha de administrador.".to_string()),
                    });
                    return focus_input(ELEVATE_PASSWORD_INPUT_ID);
                }
                self.dialog = None;
                match pending {
                    PendingDeviceOp::Mount(volume) => self.start_mount(volume, Some(password)),
                    PendingDeviceOp::Unmount(volume) => self.start_unmount(volume, Some(password)),
                    PendingDeviceOp::Format {
                        target,
                        filesystem,
                        label,
                    } => self.start_format(target, filesystem, label, Some(password)),
                }
            }
            Dialog::Compress {
                paths,
                name,
                format,
                level,
                error: _,
            } => {
                let name = name.trim().to_string();
                if let Err(err) = archive::validate_archive_name(&name) {
                    self.dialog = Some(Dialog::Compress {
                        paths,
                        name,
                        format,
                        level,
                        error: Some(err),
                    });
                    return focus_input(COMPRESS_NAME_INPUT_ID);
                }
                let dest = self
                    .current_dir
                    .join(format!("{name}.{}", format.extension()));
                if dest.exists() {
                    self.dialog = Some(Dialog::Compress {
                        paths,
                        name,
                        format,
                        level,
                        error: Some(format!(
                            "Já existe um arquivo chamado “{}”.",
                            file_name_of(&dest)
                        )),
                    });
                    return focus_input(COMPRESS_NAME_INPUT_ID);
                }
                self.dialog = None;
                self.archive_busy = Some(dest.clone());
                self.status = Some(StatusMessage::info(format!(
                    "Compactando em “{}”…",
                    file_name_of(&dest)
                )));
                let task_paths = paths.clone();
                let task_dest = dest.clone();
                let task_name = name.clone();
                Task::perform(
                    async move { archive::compress_archive(&task_paths, &task_dest, format, level) },
                    move |result| Message::ArchiveCompressed {
                        dest: dest.clone(),
                        paths: paths.clone(),
                        name: task_name.clone(),
                        format,
                        level,
                        result,
                    },
                )
            }
        }
    }

    fn copy_selection(&mut self, cut: bool) -> Task<Message> {
        if self.selection.is_empty() {
            return Task::none();
        }
        let paths: Vec<PathBuf> = fs::prune_nested(self.selection.iter().cloned());
        let count = paths.len();
        let verb = if cut { "recortado(s)" } else { "copiado(s)" };
        self.status = Some(StatusMessage::info(format!(
            "{count} {} {verb}. Use Ctrl+V para colar.",
            items_word(count)
        )));
        self.clipboard = Some(ClipboardOp { paths, cut });
        Task::none()
    }

    fn paste_clipboard(&mut self) -> Task<Message> {
        let Some(op) = self.clipboard.clone() else {
            self.status = Some(StatusMessage::info("Nada para colar."));
            return Task::none();
        };
        if self.dialog.is_some() || self.location_edit.is_some() {
            return Task::none();
        }
        self.next_op_id = self.next_op_id.wrapping_add(1);
        let id = self.next_op_id;
        let dest = self.current_dir.clone();
        let cut = op.cut;
        let items = fs::prune_nested(op.paths.iter().cloned()).len();
        match self.op_queue.enqueue(id, op, dest, items) {
            Ok(()) => {
                self.pending_ops.push_back(id);
                let queue_len = self.pending_ops.len();
                let suffix = if queue_len > 1 {
                    format!(" ({queue_len} na fila)")
                } else {
                    String::new()
                };
                let verb = if cut { "mover" } else { "copiar" };
                self.status = Some(StatusMessage::info(format!(
                    "{items} {} na fila para {verb}…{suffix}",
                    items_word(items)
                )));
                if cut {
                    // Recortar enfileira uma única vez; evita duplicar o
                    // movimento se o usuário apertar Ctrl+V de novo.
                    self.clipboard = None;
                }
            }
            Err(err) => {
                self.status = Some(StatusMessage::error(err));
            }
        }
        Task::none()
    }

    fn save_config(&self) -> Task<Message> {
        let config = self.config.clone();
        Task::perform(
            async move { save_config_queued(config) },
            Message::ConfigSaved,
        )
    }
}

static CONFIG_TX: OnceLock<Mutex<mpsc::Sender<FilesConfig>>> = OnceLock::new();
static OP_EVENT_RX: OnceLock<
    Mutex<Option<iced::futures::channel::mpsc::UnboundedReceiver<OpEvent>>>,
> = OnceLock::new();

fn operation_events() -> impl iced::futures::Stream<Item = OpEvent> {
    let receiver = OP_EVENT_RX
        .get()
        .and_then(|lock| lock.lock().ok().and_then(|mut guard| guard.take()));
    iced::futures::stream::unfold(receiver, |state| async move {
        let mut receiver = state?;
        receiver.next().await.map(|event| (event, Some(receiver)))
    })
}

/// Serializa gravações de preferências num worker dedicado e coalesce pedidos
/// pendentes (sempre gravando o estado mais recente), evitando que respostas
/// fora de ordem de tasks concorrentes sobrescrevam uma configuração nova.
fn config_sender() -> &'static Mutex<mpsc::Sender<FilesConfig>> {
    CONFIG_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<FilesConfig>();
        let _ = std::thread::Builder::new()
            .name("rde-files-config".to_string())
            .spawn(move || {
                while let Ok(mut config) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        config = newer;
                    }
                    if let Err(err) = config.save() {
                        tracing::warn!(%err, "não foi possível salvar as preferências");
                    }
                }
            });
        Mutex::new(tx)
    })
}

fn save_config_queued(config: FilesConfig) -> Result<(), String> {
    let sender = config_sender()
        .lock()
        .map_err(|_| "canal de configuração indisponível".to_string())?;
    sender
        .send(config)
        .map_err(|_| "canal de configuração indisponível".to_string())
}

fn focus_input(id: &'static str) -> Task<Message> {
    let focus: Task<Message> = iced::widget::operation::focus(id);
    let end: Task<Message> = iced::widget::operation::move_cursor_to_end(id);
    Task::batch([focus, end])
}

fn unfocus_all() -> Task<Message> {
    iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
}

fn scroll_to_y(y: f32) -> Task<Message> {
    use iced::widget::operation::{AbsoluteOffset, scroll_to};
    scroll_to(
        SCROLL_ID,
        AbsoluteOffset {
            x: None,
            y: Some(y.max(0.0)),
        },
    )
}

fn unique_archive_base(dir: &Path, base: &str, extension: &str) -> String {
    let base = base.trim();
    let base = if base.is_empty() { "arquivo" } else { base };
    if !dir.join(format!("{base}.{extension}")).exists() {
        return base.to_string();
    }
    for n in 2.. {
        let candidate = format!("{base} ({n})");
        if !dir.join(format!("{candidate}.{extension}")).exists() {
            return candidate;
        }
    }
    unreachable!()
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn items_word(count: usize) -> &'static str {
    if count == 1 { "item" } else { "itens" }
}

fn watch_directory(key: &DirWatchKey) -> impl iced::futures::Stream<Item = ()> + use<> {
    rde_platform::watch::dir_watch(&key.0)
}

fn watch_appearance() -> impl iced::futures::Stream<Item = ()> {
    rde_platform::watch::config_watch()
}

fn watch_devices() -> impl iced::futures::Stream<Item = ()> {
    rde_platform::watch::devices_watch()
}

pub fn run() -> iced::Result {
    let mut application = iced::application(FilesApp::boot, FilesApp::update, view::view)
        .title(FilesApp::window_title)
        .subscription(FilesApp::subscription)
        .theme(|app: &FilesApp| {
            if app.theme.is_dark() {
                iced::Theme::Dark
            } else {
                iced::Theme::Light
            }
        })
        .window(window::Settings {
            size: Size::new(1120.0, 720.0),
            min_size: Some(Size::new(820.0, 520.0)),
            position: window::Position::Centered,
            ..window::Settings::default()
        });

    for font in rde_ui::fonts::BUNDLED_FONTS {
        application = application.font(font);
    }

    application.run()
}
