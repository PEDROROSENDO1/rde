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
| `chrono` | shell, rde-files | Relógio/data local e datas de arquivos |
| `clap` | install-rde | CLI do instalador |
| `mimalloc` | shell, rde-settings, rde-files | Alocador global |
| `zeroize` | shell, rde-files | Senhas de Wi-Fi e de elevação administrativa zerizadas em memória |
| `tempfile` | dev/core | Testes de escrita atômica |
| `dhat` | shell (opcional) | Profiling de heap via feature `profile-dhat` |
| `futures` | `rde-platform` | Streams de relógio/watcher |
| `zbus` | `rde-platform`, `rde-polkit-agent` | D-Bus: UDisks2 (montagem sem senha) e agente de autenticação Polkit do RDE |
| `wayland-client` / `wayland-protocols-wlr` | `rde-platform`, `rde-wallpaper` | `wlr-output-management` (monitores) e `wlr-layer-shell` + `wl_shm` (papel de parede) |
| `image` | `rde-platform` | Decodificação/geração de PNG, JPEG, WebP, BMP, TIFF e GIF dos papéis de parede (AVIF via `ffmpeg`) |
| `fast_image_resize` | `rde-platform` | Redimensionamento de imagens estáticas para a resolução exata do monitor |
| `libc` | `rde-platform` | Sinalizar/verificar o PID do daemon `rde-wallpaper`, UID atual e checagem de root em `account`, runtime de gravação |
| `ashpd` 0.14 | `rde-platform::recording` | Portal `org.freedesktop.portal.ScreenCast` (D-Bus/zbus): seleção de monitor e FD do PipeWire |
| `lamco-pipewire` 0.13 | `rde-platform::recording` | Leitura dos quadros do stream PipeWire em thread dedicada (`PipeWireThreadManager`, conversão BGRA) |
| `tokio` | `rde-platform::recording` | Runtime assíncrono do cliente D-Bus/portal durante a gravação |
| `toml` | `rde-platform::hotkeys` | Leitura/validação e inserção preservando formato de `~/.config/pila/config.toml` (`[bindings]`) |
| `ffmpeg` (externo) | `rde-platform::capture/recording` | Encoder WebP com perdas (`libwebp`) e gravador WebM (`libvpx`/`libvpx-vp9` + `libopus`/`libvorbis`) |
| `grim` (externo) | `rde-platform::capture` | Captura Wayland `wlr-screencopy` (`PILA_OUTPUT` para monitor sob o ponteiro, `-g` para região e `-T` para janela) |
| `slurp` (externo) | `rde-platform::capture` | Seleção interativa de região (geometria para `grim -g`) |

## `iced_layershell` e o patch local

O RDE usa `iced_layershell = "=0.18.0"` com um patch em
`vendor/iced_layershell/`. Motivo: a crate depende de `winit-core 0.31.0-beta`,
cujo `NativeKeyCode` é `#[non_exhaustive]`; o `match` da crate não cobre o
wildcard e não compila. O patch adiciona `_ => NativeCode::Unidentified` e
remove um import não usado. Remova o patch quando upstream corrigir.

## Avaliados e não adotados

| Crate | Situação |
|---|---|
| `zbus` | Adotado em `rde-platform::storage` para UDisks2 (mount/unmount sem senha de dispositivos removíveis). Ainda recomendado para UPower, NetworkManager, logind, MPRIS e notificações no lugar de `nmcli`, `pactl`/`wpctl` e `systemctl`. |
| `freedesktop-desktop-entry` | Alternativa ao parser `.desktop` manual; útil se precisarmos de nomes localizados, `TryExec`, `OnlyShowIn` e escapes completos. |
| `clap_complete` / `clap_mangen` | Completions e man page para `install-rde`; baixo custo. |
| `criterion` / `divan` | Benchmarks de catálogo, busca e reconciliação de janelas. |
| `cargo-audit` / `cargo-deny` | Podem entrar no CI. |
| `ignore` / `rayon` | `rde-files` usa `std::fs`, cacheia os índices filtrados/ordenados e lê diretórios fora da UI thread; reavaliar `rayon` se a leitura de pastas gigantes virar gargalo e `ignore` se a busca recursiva crescer. |
| `toml_edit` | Não adotado: `rde` usa RON e, para o `config.toml` do Pila, insere linhas preservando o texto com `toml` sem reformatar o arquivo. |
| `jwalk` | Não adicionar; a própria crate recomenda alternativas. |
| `mpris`, `networkmanager`, `bluez-async` | Evitar a stack D-Bus antiga; usar `zbus`. |
| `notify-rust` | Só faz sentido quando houver servidor de notificações. |
| `sys-mount` | Evitar privilégio; `rde-platform::storage` usa UDisks2 via `zbus` para montar/desmontar (política Polkit do UDisks2 não pede senha para dispositivos removíveis no usuário ativo) e mantém `lsblk`/`mount`/`umount`/`wipefs`/`mkfs.*` com `pkexec`/`sudo` para formatação e fallback. |
| `zip`, `tar`, `sevenz-rust` | Não adotados: `rde-platform::archive` usa `bsdtar`/libarchive (com fallbacks `tar`/`unzip`/`zip`/`7z`), cobrindo tar/tar.*/zip/7z e níveis de compressão sem aumentar o binário. |
| `ashpd` | Adotado em `rde-platform::recording` (ScreenCast); ainda candidato para notificações/UPower no futuro. |
| `rfd`, `regex`, `sysinfo`, `kamadak-exif`, `blake3`, `wl-clipboard-rs`, `tokio-util`, `rkyv` | Thumbnails e integrações futuras; ainda não usados por Settings/Files. |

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
