# 🧩 Crates e dependências

> Este documento reflete o estado atual do RDE. Ao contrário do backlog antigo
> herdado do PenguinDE, aqui só entram crates usados ou avaliados para este
> workspace. “Adotado” significa que aparece no `Cargo.toml` e tem uso real.

## Adotados

| Crate | Onde | Para quê |
|---|---|---|
| `iced` 0.14 | `rde-ui`, `rde-shell` | Renderização, widgets, `Task`/subscriptions |
| `iced-shadcn` 0.5.1 | `rde-ui`, `rde-shell` | Tema, botões, tooltips, popovers, dropdowns |
| `iced_layershell` 0.18 | `rde-shell` | Superfícies layer-shell (barra, dock, overlay) |
| `iced_term` 0.8 (`alacritty_terminal` 0.25, `vte` 0.15) | `rde-terminal` | Emulador de terminal real: PTY, VT/ANSI/truecolor, scrollback, seleção, mouse, copiar/colar e links |
| `freedesktop-icons` | `rde-ui` | Resolução de ícones reais dos apps |
| `xdg` | `rde-core`, `rde-platform` | Descoberta de `.desktop` e diretórios de dados |
| `notify` | `rde-platform` | Watcher de `config.ron`, `theme.ron`, `.desktop`, pasta aberta e dispositivos em `/dev` |
| `postcard` | `rde-core` | Cache binário do catálogo de apps |
| `ron` | `rde-core` | Configuração e tema |
| `serde` / `serde_json` | core/platform | Serialização e IPC do `pila` |
| `thiserror` | `rde-core` | Erros tipados de configuração |
| `anyhow` | `install-rde` | Contexto de erro no CLI |
| `tracing` / `tracing-subscriber` | todo o workspace | Logs e spans |
| `smallvec` | shell | Listas curtas da dock sem alocação |
| `shlex` | core/platform | Parse seguro de `Exec=` |
| `unicode-segmentation` / `unicode-width` | core | Truncamento sem quebrar emoji/acento |
| `chrono` | shell, rde-platform, rde-files, rde-lock | Relógio/data local (horário da luz laranja), datas de arquivos e relógio da tela de bloqueio |
| `clap` | install-rde | CLI do instalador |
| `mimalloc` | shell, rde-settings, rde-files, rde-tasks, rde-lock | Alocador global |
| `zeroize` | shell, rde-files, rde-lock | Senhas de Wi-Fi, de elevação administrativa e de desbloqueio zerizadas em memória |
| `tempfile` | dev/core | Testes de escrita atômica |
| `dhat` | shell (opcional) | Profiling de heap via feature `profile-dhat` |
| `futures` | `rde-platform` | Streams de relógio/watcher |
| `zbus` | `rde-platform`, `rde-polkit-agent` | D-Bus: UDisks2 (montagem sem senha) e agente de autenticação Polkit do RDE |
| `wayland-client` / `wayland-protocols-wlr` | `rde-platform`, `rde-wallpaper`, `rde-lock` | `wlr-output-management` (monitores), `wlr-gamma-control` (luz laranja), `wlr-layer-shell` + `wl_shm` (papel de parede) e `ext-session-lock-v1`/`ext-idle-notify-v1` (bloqueio e inatividade via SCTK 0.20) |
| `smithay-client-toolkit` 0.20 | `rde-lock` | Cliente Wayland `ext-session-lock-v1`, teclado/ponteiro e `wl_shm` para o bloqueador de sessão |
| `tiny-skia` / `cosmic-text` | `rde-lock` | Renderização por software da tela de bloqueio (formas, fundo e texto com a mesma tipografia empacotada do greeter) |
| `libpam` (externo, FFI) | `rde-lock` | Autenticação da senha do usuário atual para desbloquear a sessão sem encerrar os apps |
| `image` | `rde-platform` | Decodificação/geração de PNG, JPEG, WebP, BMP, TIFF e GIF dos papéis de parede e miniaturas do `rde-files` (AVIF/HEIC/SVG via fallback `ffmpeg`) |
| `fast_image_resize` | `rde-platform` | Redimensionamento de imagens estáticas para a resolução exata do monitor e miniaturas 256 px do `rde-files` |
| `libc` | `rde-platform` | Sinalizar/verificar o PID do daemon `rde-wallpaper`, UID atual e checagem de root em `account`, runtime de gravação |
| `ashpd` 0.14 | `rde-platform::recording` | Portal `org.freedesktop.portal.ScreenCast` (D-Bus/zbus): seleção de monitor e FD do PipeWire |
| `lamco-pipewire` 0.13 | `rde-platform::recording` | Leitura dos quadros do stream PipeWire em thread dedicada (`PipeWireThreadManager`, conversão BGRA) |
| `tokio` | `rde-platform::recording` | Runtime assíncrono do cliente D-Bus/portal durante a gravação |
| `evdev` 0.13.2 | `rde-platform::autoclick` | Ponteiro virtual via `/dev/uinput` com eixos absolutos `ABS_X`/`ABS_Y` e botões (AutoClick contínuo e script funcionam em Wayland sem protocolo do compositor) |
| `toml` | `rde-platform::hotkeys` | Leitura/validação e inserção preservando formato de `~/.config/pila/config.toml` (`[bindings]`) |
| `toml_edit` | `rde-platform::pila_blur` | Edição preservando comentários da regra `[[layer-rule]]` `rde-dock` (`blur-strength`) em `~/.config/pila/config.toml` |
| `ffmpeg` (externo) | `rde-platform::capture/recording/thumbnail` | Encoder WebP com perdas (`libwebp`), gravador WebM (`libvpx`/`libvpx-vp9` + `libopus`/`libvorbis`) e frame representativo de miniaturas de vídeo (1 thread, timeout 8 s) |
| `pdftoppm` / `gs` (externos) | `rde-platform::thumbnail` | Primeira página de PDF em PNG para miniatura (poppler; fallback ghostscript), com timeout e limites de tamanho |
| `pacman` (externo) | `install-rde` | Instala o catálogo `ARCH_PACKAGE_GROUPS` de dependências oficiais do Arch Linux com `pacman -S --needed --noconfirm` (via `sudo`/`pkexec` quando necessário); `--install-deps` executa só essa etapa e o fluxo normal detecta pacotes ausentes com `pacman -Qq` e pergunta/instala antes dos arquivos |
| `sshfs` / `ssh` (externos) | `rde-platform::vdisk` | Discos virtuais SSH/SFTP: monta cada servidor em `$XDG_RUNTIME_DIR/rocket/rde-files/vdisks/<id>` para que todo o `rde-files` (`std::fs`, cópia, miniaturas, arrastar/soltar) funcione sem camada VFS própria. Autenticação tenta `ssh-agent`/chaves primeiro (`BatchMode=yes`) e usa `SSH_ASKPASS` com arquivo temporário `0600` só quando o servidor pede senha; `fusermount3` desmonta sem root |
| `grim` (externo) | `rde-platform::capture` | Captura Wayland `wlr-screencopy` (`PILA_OUTPUT` para monitor sob o ponteiro, `-g` para região e `-T` para janela) |
| `slurp` (externo) | `rde-platform::capture` | Seleção interativa de região (geometria para `grim -g`) |

## `iced_layershell` e o patch local

O RDE usa `iced_layershell = "=0.18.0"` com um patch em
`vendor/iced_layershell/`. Motivo: a crate depende de `winit-core 0.31.0-beta`,
cujo `NativeKeyCode` é `#[non_exhaustive]`; o `match` da crate não cobre o
wildcard e não compila. O patch adiciona `_ => NativeCode::Unidentified` e
remove um import não usado. Remova o patch quando upstream corrigir.

## `iced_term` e o patch local

O `rde-terminal` usa `iced_term` 0.8 com patch em `vendor/iced_term/`:

- teclado: usa os modificadores do próprio evento (Ctrl/Alt), envia `ESC + tecla`
  em Alt+tecla, corrige `Ctrl+U`, adiciona `Ctrl+Space`/`Ctrl+Backspace` e
  permite bindings explícitos de supressão (`BindingAction::Ignore`) para que
  `Ctrl+Shift+T/W` e `F2` fiquem com a UI sem também chegar ao PTY;
- foco: clicar dentro do terminal foca; clicar na toolbar não desfoca;
- abas: o estado do widget detecta a troca de terminal e força um resize no
  PTY novo, que antes ficava preso em 80x50;
- cursor: desenha o bloco invertido corretamente (independente de APP_CURSOR)
  e evita divisão por célula zero;
- subscription: encerra sem pânico quando uma aba é fechada.

Remova o patch quando upstream incorporar as correções.

## Avaliados e não adotados

| Crate | Situação |
|---|---|
| `zbus` | Adotado em `rde-platform::storage` para UDisks2 (mount/unmount sem senha de dispositivos removíveis). Ainda recomendado para UPower, NetworkManager, logind, MPRIS e notificações no lugar de `nmcli`, `pactl`/`wpctl` e `systemctl`. |
| `freedesktop-desktop-entry` | Alternativa ao parser `.desktop` manual; útil se precisarmos de nomes localizados, `TryExec`, `OnlyShowIn` e escapes completos. |
| `clap_complete` / `clap_mangen` | Completions e man page para `install-rde`; baixo custo. |
| `criterion` / `divan` | Benchmarks de catálogo, busca e reconciliação de janelas. |
| `cargo-audit` / `cargo-deny` | Podem entrar no CI. |
| `ignore` / `rayon` | `rde-files` usa `std::fs`, cacheia os índices filtrados/ordenados e lê diretórios fora da UI thread. As miniaturas usam um pool próprio de 1–3 threads com fila cancelável por viewport/época (`apps/rde-files/src/thumbs.rs`); `rayon` não foi adotado porque um pool paralelo fixo não oferece priorização lazy nem descarte de tarefas obsoletas. `ignore` continua candidato só se a busca recursiva crescer. |
| `jwalk` | Não adicionar; a própria crate recomenda alternativas. |
| `mpris`, `networkmanager`, `bluez-async` | Evitar a stack D-Bus antiga; usar `zbus`. |
| `notify-rust` | Só faz sentido quando houver servidor de notificações. |
| `sys-mount` | Evitar privilégio; `rde-platform::storage` usa UDisks2 via `zbus` para montar/desmontar (política Polkit do UDisks2 não pede senha para dispositivos removíveis no usuário ativo) e mantém `lsblk`/`mount`/`umount`/`wipefs`/`mkfs.*` com `pkexec`/`sudo` para formatação e fallback. |
| `ssh2` / `russh` / `rclone` | Não adotados para discos virtuais: um cliente SFTP embutido exigiria um VFS próprio em `fs.rs`/`ops.rs`/miniaturas ou uma implementação FUSE, aumentando muito o binário e duplicando o comportamento de `std::fs`. `rde-platform::vdisk` reutiliza o `sshfs` (FUSE) já esperado em desktop Linux e o OpenSSH do sistema; `sshfs` continua opcional e o app degrada com mensagem clara se faltar. |
| `zip`, `tar`, `sevenz-rust` | Não adotados: `rde-platform::archive` usa `bsdtar`/libarchive (com fallbacks `tar`/`unzip`/`zip`/`7z`), cobrindo tar/tar.*/zip/7z e níveis de compressão sem aumentar o binário. |
| `ashpd` | Adotado em `rde-platform::recording` (ScreenCast); ainda candidato para notificações/UPower no futuro. |
| `rfd`, `regex`, `sysinfo`, `kamadak-exif`, `blake3`, `wl-clipboard-rs`, `tokio-util`, `rkyv` | Não adotados nas miniaturas: o pipeline usa `image`/`fast_image_resize` + `ffmpeg`/`pdftoppm` já disponíveis, chave FNV-128 estável derivada de caminho/tamanho/mtime (`blake3` seria overkill), cache LRU próprio (`rkyv` não é necessário para PNGs) e workers `std::thread` com `Condvar`. `kamadak-exif` fica como melhoria futura para orientação de fotos; `regex`/`sysinfo` seguem para integrações futuras. |
| `enigo` 0.6.1 | Avaliado para o AutoClick e descartado: no Wayland exige `zwlr_virtual_pointer_manager_v1` (não exposto pelo Pila) ou `libei`; `location()` não é implementado no Wayland. |
| `uinput` 0.1.3 | Descartado: wrapper antigo (licença WTFPL); `evdev` cobre `VirtualDevice`/`AttributeSet` com manutenção ativa. |
| `clickr` 0.1.1 / `autoclicke-rs` 0.2.0 | Avaliados como referência de implementação (ambos usam `evdev` + uinput), mas são apps CLI/GUI e não bibliotecas reutilizáveis; o worker do AutoClick foi implementado diretamente em `rde-platform::autoclick`. |

## Estado do layer-shell

- `rde-shell` continua abrindo como janela de preview por padrão.
- `rde --layershell` (ou `RDE_LAYERSHELL=1`) usa `iced_layershell::daemon`:
  - barra superior como superfície layer-shell inicial;
  - dock criada como superfície separada na base (com auto-hide);
  - launcher/Control Center/diálogos em superfícies overlay persistentes,
    com input e teclado ligados apenas enquanto abertas.
- No modo layer-shell os popovers/dropdowns da barra são substituídos por
  ações que abrem o Control Center, porque a superfície da barra é pequena e
  não deve roubar input das janelas. Tooltips da dock também ficam desativados.
- Multi-monitor ainda não é tratado; a superfície usa o output ativo.

## Próximos crates recomendados

1. **`zbus`** — event-driven para bateria, rede, energia e notificações.
2. **`freedesktop-desktop-entry`** — se o parser atual começar a crescer.
3. **`criterion`/`divan`** + `cargo audit`/`deny` no CI.
