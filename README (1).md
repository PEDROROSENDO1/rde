# RocketDesktop (RDE)

Ambiente desktop modular em Rust sobre o compositor `pila`/`rpila` (Wayland).
O shell, o design system e os aplicativos compartilham os mesmos componentes,
tema e configuração.

## Estrutura

```text
apps/
  rde-shell/       # headerbar, dock, launcher e control center
  install-rde/     # instalador CLI
  rde-settings/    # Configurações: tema, papel de parede, monitores, áudio, energia, rede/Wi-Fi, Bluetooth, apps padrão, conta, dock, barra e login
  rde-wallpaper/   # daemon do papel de parede (layer-shell por monitor, imagens e animações)
  rde-files/       # arquivos: locais, lixeira, discos, compactação, AppImage, fila de cópia com progresso, menu de contexto
  rde-tasks/       # gerenciador de tarefas: processos, desempenho, apps de inicialização e serviços systemd
  rde-polkit-agent/# agente Polkit nativo (diálogo gráfico de autenticação)
  rde-greeter/     # tela de login minimalista (greetd)
crates/
  rde-core/        # domínio: tema, config atômica, catálogo .desktop
  rde-ui/          # design system sobre iced + iced-shadcn
  rde-platform/    # integração com compositor/OS (sem iced)
extra/             # sessão Wayland, .desktop, greetd, systemd
docs/
```

## Documentação

- [Arquitetura do workspace](docs/ARCHITECTURE.md)
- [UI, componentes e superfícies](docs/UI.md)
- [Crates e recomendações](docs/CRATES.md)

## Qualidade

O CI em `.github/workflows/ci.yml` roda, em cada push/PR:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace
```

## Requisitos

- Rust 1.100+ (`edition 2024`), fixado em `rust-toolchain.toml`;
- ambiente Wayland (`WAYLAND_DISPLAY`) para executar o shell;
- GPU com Vulkan ou fallback por software (wgpu);
- opcionalmente, para recursos extras do `rde-files`: `bsdtar`/`libarchive` (ou
  `tar`, `unzip`, `zip`, `7z`) para compactar/extrair `.tar*`, `.zip` e `.7z`;
  `udisks2` para montar/desmontar dispositivos removíveis sem senha (como no
  Nautilus/Dolphin); `sshfs` + `openssh` + `fuse3` para discos virtuais
  SSH/SFTP; e `pkexec`/`sudo` para formatar e como fallback de montagem quando
  o UDisks2 não estiver disponível;
- para papel de parede animado/vídeos e AVIF: `ffmpeg`/`ffprobe` (imagens
  estáticas comuns não exigem ffmpeg);
- para o áudio do Control Center e de Configurações: `pipewire-pulse` (ou
  PulseAudio) com `pactl`, ou `wireplumber`/`wpctl`;
- para as seções de sistema de Configurações: `networkmanager` (`nmcli`) para
  Rede e Wi-Fi, `bluez`/`bluez-utils` (`bluetoothctl`) para Bluetooth,
  `power-profiles-daemon` (`powerprofilesctl`, opcional) para perfis de
  energia, `xdg-utils` (`xdg-mime`) para ler os aplicativos padrão, e
  `shadow` (`chfn`/`chpasswd`) com `polkit`/`pkexec` para alterar nome e senha
  da conta;
- para captura de tela e gravação (Wayland, sem X11): `grim` (captura via
  `wlr-screencopy`), `slurp` para selecionar uma região interativamente,
  `ffmpeg` com `libwebp`/`libvpx`/`libopus`/`libvorbis`,
  `pipewire`/`libpipewire-0.3` + `xdg-desktop-portal` com backend ScreenCast
  (no Pila, o portal nativo `pila`), e opcionalmente `pactl`
  (`pipewire-pulse`/PulseAudio) para o áudio do monitor padrão e
  `notify-send` (`libnotify`) para os avisos — veja [Captura de tela e
  gravação](#captura-de-tela-e-gravação).

### Dependências no Arch Linux

O `install-rde` instala automaticamente todos os pacotes oficiais do Arch
Linux necessários ao desktop com `pacman -S --needed` (elevando com `sudo` ou
`pkexec` quando não estiver rodando como root):

```bash
# Instala somente as dependências oficiais e sai (--needed evita reinstalar)
sudo ./target/release/install-rde --install-deps --yes

# Durante uma instalação normal, pacotes ausentes são detectados e instalados
# automaticamente com --yes (ou após confirmação no terminal)
sudo ./target/release/install-rde --yes
```

O catálogo cobre **base gráfica/compilação, sessão/login, captura, áudio,
energia, Polkit, discos/formatos, arquivos/compressão, discos virtuais SSH/SFTP
e configurações do sistema** — incluindo `sshfs`, `openssh` e `fuse3`. Para
instalar manualmente a mesma lista:

```bash
sudo pacman -S --needed \
  base-devel pkgconf clang rustup wayland libxkbcommon systemd-libs mesa \
  libx11 libxcursor \
  greetd grim slurp libnotify xdg-desktop-portal xdg-desktop-portal-wlr \
  pipewire pipewire-pulse wireplumber ffmpeg power-profiles-daemon brightnessctl \
  polkit udisks2 util-linux e2fsprogs btrfs-progs dosfstools exfatprogs ntfs-3g \
  libarchive unzip zip p7zip tar gzip bzip2 xz zstd fuse2 fuse3 sshfs openssh \
  xdg-utils glib2 poppler ghostscript \
  networkmanager bluez bluez-utils shadow
```

> **Fora do catálogo automático:** o compositor `pila`/`rpila` precisa ser
> instalado separadamente (não é pacote oficial do Arch). Escolha também o
> driver Vulkan do seu hardware (`vulkan-intel`, `vulkan-radeon` ou
> `vulkan-swrast`).

O `install-rde --check-deps` informa o que está faltando e lista os pacotes
oficiais ausentes com o comando sugerido (`--install-deps --yes`). O
`rde-polkit-agent` já é compilado junto do workspace e instalado pelo
`install-rde`; ele não cria entrada `.desktop` porque aparece como um diálogo
overlay do sistema, não como um aplicativo.

## Compilar e executar

```bash
# Verifica todo o workspace
cargo check --workspace

# Executa o preview do shell (janela comum)
cargo run -p rde-shell

# Executa como superfícies layer-shell (barra + dock + overlay)
cargo run -p rde-shell -- --layershell

# Build otimizado de tudo (rde + install-rde)
cargo build --release --workspace
```

Saídas relevantes:

```text
target/release/rde
target/release/rde-polkit-agent
target/release/rde-settings
target/release/rde-files
target/release/rde-tasks
target/release/rde-wallpaper
target/release/install-rde
```

O shell inicia automaticamente o `rde-polkit-agent` (se presente ao lado do
binário ou no `PATH`), para que `pkexec`, UDisks2 e outros aplicativos que usam
Polkit mostrem um diálogo gráfico de senha. Para testar o registro do agente:

```bash
./target/release/rde-polkit-agent --check
```

## Layer-shell e workspaces

O modo padrão é uma janela de preview. Com `--layershell` (ou
`RDE_LAYERSHELL=1`), o shell sobe como superfícies layer-shell: barra superior,
dock ancorada, launcher com superfície própria abaixo da barra (com a dock
desenhada dentro) e overlay para Control Center/menus/diálogos. As superfícies
são persistentes (fechar um painel só desliga input/teclado), então elas não
são recriadas a cada abertura.

No Pila, o shell anima os próprios painéis; para o compositor não sobrepor a
animação de camada dele, é possível desligá-la para os namespaces do shell:

```toml
[[layer-rule]]
namespace = "rde-*"
animations = false
```

Veja [`docs/CONFIGS.md`](docs/CONFIGS.md) para essa e as demais opções de
configuração.

Os workspaces são lidos de `pila msg workspaces` a cada 5 s e as pills da barra
chamam `pila msg action workspace <n>`. No modo layer-shell, os popovers da
barra são substituídos pelo Control Center porque a superfície da barra é
pequena.

## Tela de login (`rde-greeter`)

O greeter autentica pelo `greetd` (`$GREETD_SOCK`), tem preview seguro aberto
pelo Settings (`Esc` fecha sem autenticar/travar) e menu de energia no canto
inferior direito com popup para cima respeitando as capacidades reais do
logind/systemd. Veja [`docs/GREETER.md`](docs/GREETER.md) para o fluxo de boot,
o fluxo do Settings e o checklist de testes.

## Instalador (`install-rde`)

O `install-rde` é independente de `iced`/compositor e instala os binários presentes em `target/release` (`rde`, `rde-settings`, `rde-files`, `rde-tasks`, `rde-terminal`, `rde-editor`, `rde-polkit-agent`, `rde-greeter`, `rde-wallpaper`), a sessão Wayland (`extra/rde-session`), o wrapper do greeter (`extra/greetd/rde-greeter-session`) e os arquivos `.desktop` dos aplicativos.

### Como funciona

- **Escopos de instalação**:
  - **Sistema** (padrão, `/usr/local`, exige `sudo`): instala sessões Wayland em `/usr/share/wayland-sessions` (onde GDM/SDDM/`greetd` procuram). Se detectar `rde-greeter`, `greetd`, `pila`/`rpila` e o usuário `greeter` no sistema, **configura automaticamente** `/etc/greetd/rde-greeter.toml`, `/etc/greetd/config.toml` (fazendo backup do anterior), `/etc/rde` e o grupo `video` para o usuário `greeter`.
  - **Usuário** (`--user`, `~/.local`, sem root): respeita `XDG_DATA_HOME` e não altera `/etc/greetd`.
  - **Prefixo customizado** (`--prefix <DIR>`): instala tudo sob o diretório informado.
- **Instalação atômica**: grava em arquivo temporário no mesmo diretório e faz `rename`, permitindo atualizar binários em execução sem falhar (`ETXTBSY`).
- **Caminhos absolutos nos `.desktop`**: reescreve `Exec=` com o caminho absoluto do binário instalado, funcionando mesmo quando o `PATH` da sessão não inclui o diretório de instalação.
- **Dependências no Arch Linux (pacman)**: antes de instalar os arquivos, consulta `pacman -Qq`, mostra os pacotes oficiais ausentes agrupados e instala com `pacman -S --needed --noconfirm` (via `sudo`/`pkexec` se necessário). Em terminal interativo pergunta uma vez; com `--yes` instala automaticamente; em `--dry-run` apenas exibe o comando. `--install-deps` faz só essa etapa e sai; `--check-deps` lista o que falta sem alterar nada. O catálogo inclui `sshfs`, `openssh`, `fuse3`, `greetd`, `udisks2`, `polkit`, `pipewire`, `networkmanager`, `bluez`, `grim`, `slurp`, ferramentas de compressão/disco e o restante das dependências oficiais; `pila`/`rpila` e drivers Vulkan específicos do hardware ficam fora e são documentados à parte.
- **Remoção limpa**: `--uninstall` remove apenas os arquivos instalados pelo `install-rde`; configurações em `~/.config/rocket`, `/etc/rde/greeter.ron`, caches e AppImages instalados pelo `rde-files` são preservados. Pacotes instalados pelo `--install-deps` não são removidos pelo `--uninstall`.

### Opções

| Opção | Descrição |
| --- | --- |
| `--user` | Instala apenas para o usuário atual em `~/.local` (sem root). |
| `--prefix <DIR>` | Instala em um prefixo arbitrário (ex.: `/opt/rde`). Conflita com `--user`. |
| `--reinstall`, `--update` | Recompila o workspace (`cargo build --release --workspace`) e reinstala todos os arquivos atualizados. Sob `sudo`, executa o `cargo` como o usuário original (`SUDO_USER`). |
| `-y`, `--yes` | Pula as perguntas de confirmação (arquivos e pacotes ausentes do Arch Linux) e instala direto. |
| `--dry-run` | Exibe o plano de instalação/remoção (incluindo o comando `pacman`) sem alterar nada no sistema. |
| `--uninstall` | Remove os arquivos instalados no escopo escolhido (pacotes do sistema são preservados). |
| `--no-desktop` | Não instala `rde-session`, `.desktop` nem configura `/etc/greetd`. |
| `--install-deps` | Instala somente as dependências oficiais do Arch Linux ausentes via `pacman -S --needed` e sai. Aceita `--dry-run` e `--yes`; não exige o repositório. |
| `--check-deps` | Verifica dependências de tempo de execução (`pila`, `bsdtar`, `lsblk`, `mkfs.*`, `udisks2`, `polkit`, `sshfs`, etc.) e lista os pacotes oficiais ausentes com o comando sugerido; não altera nada. |
| `--source <DIR>` | Define manualmente a raiz do repositório (normalmente detectada pelo caminho do binário). |
| `--bin-dir <DIR>` | Define manualmente o diretório onde estão os binários compilados (padrão: `target/release`). |

### Exemplos

```bash
# Usuário (~/.local), sem root
./target/release/install-rde --user --yes

# Sistema (/usr/local) + configuração automática do greetd (quando presente)
sudo ./target/release/install-rde --yes

# Recompilar e reinstalar tudo atualizado
sudo ./target/release/install-rde --reinstall --yes
./target/release/install-rde --user --reinstall --yes

# Prefixo arbitrário
./target/release/install-rde --prefix /opt/rde --yes

# Simular / remover no mesmo escopo
./target/release/install-rde --user --dry-run
./target/release/install-rde --user --uninstall --yes

# Conferir dependências de tempo de execução e pacotes Arch Linux ausentes
./target/release/install-rde --check-deps

# Instalar todas as dependências oficiais do Arch Linux (pacman -S --needed)
sudo ./target/release/install-rde --install-deps --yes
./target/release/install-rde --install-deps --dry-run
```

## Configuração

```text
~/.config/rocket/rde/config.ron   # dock, headerbar, apps fixados, modo do tema
~/.config/rocket/rde/theme.ron    # tokens de tema (criado no primeiro boot)
~/.cache/rocket/rde/apps.postcard # índice de apps (regenerado quando um .desktop muda)
```

Apps usam o mesmo namespace: `~/.config/rocket/<app>/config.ron`
(ex.: `~/.config/rocket/rde-settings/config.ron`).

A escrita é atômica (`tmp + fsync + rename`) e o shell recarrega sozinho quando
os arquivos mudam (watcher `notify`, sem polling). O índice de aplicativos usa
`postcard` + fingerprint de caminho/tamanho/`mtime`, então editar, instalar ou
remover um `.desktop` invalida o cache automaticamente.

## Captura de tela e gravação

O RDE captura a tela (WebP) e grava a tela em vídeo (WebM com VP8/VP9 +
Opus/Vorbis) **somente em Wayland**, sem `x11grab`, `XRecord` ou `xdotool`:

- **Screenshot** — `grim` (protocolo Wayland `wlr-screencopy`; quando chamado
  por um atalho do Pila, respeita `PILA_OUTPUT` e captura o monitor sob o
  ponteiro) gera PNG em memória; o RDE converte para WebP usando o encoder
  WebP nativo (`image`, VP8L sem perdas) ou `ffmpeg`/`libwebp` com qualidade
  configurável. Os arquivos vão para
  `~/Pictures/screenshot_<AAAAMMDD-HHMMSS>.webp` (respeitando
  `XDG_PICTURES_DIR`), sem sobrescrever capturas do mesmo segundo. O alvo pode
  ser a **tela inteira**, uma **região** (`slurp` + `grim -g`, cancelar com
  Esc não gera erro) ou uma **janela** específica da lista do Pila
  (`grim -T <id>` via IPC de janelas do compositor).
- **Gravação** — portal `org.freedesktop.portal.ScreenCast` (no Pila, o backend
  nativo `portal`; funciona também em outros compositores via
  `xdg-desktop-portal-wlr`, GNOME ou KDE) entrega um FD do PipeWire e o stream
  escolhido; `lamco-pipewire` lê os quadros em thread dedicada; o RDE
  normaliza para BGRA e envia por stdin ao `ffmpeg`, que codifica vídeo
  (`libvpx`/`libvpx-vp9`) e, opcionalmente, o áudio do monitor padrão
  (`pactl get-default-sink` + `.monitor`, `libopus` ou `libvorbis`) em
  `~/Videos/recording_<AAAAMMDD-HHMMSS>.webm` (respeitando `XDG_VIDEOS_DIR`).
  A origem padrão fica em `recording.source` do `capture.ron`
  (`Monitor` = tela inteira/monitor/região ou `Window` = janela, conforme o
  seletor do portal do Pila).

Os atalhos globais são registrados pelo compositor Pila em
`~/.config/pila/config.toml` (`[bindings]`), sem exigir `evdev`, `xbindkeys`
ou permissão em `/dev/input`. O RDE lê esse arquivo, identifica as teclas já
ocupadas (inclusive os padrões do Pila quando `default-bindings = true`) e o
instalador **nunca sobrescreve** bindings existentes, como
`Mod+Shift+S`/`Mod+Ctrl+S`.

Configuração e comandos:

```bash
# Cria ~/.config/rocket/rde/capture.ron (opcional; ausente usa os padrões)
./target/release/rde capture config init

# Captura e gravação (também disponíveis no Control Center)
./target/release/rde capture screenshot                    # tela inteira
./target/release/rde capture screenshot --region           # slurp + grim
./target/release/rde capture screenshot --window <id-pila> # janela específica
./target/release/rde capture record toggle                 # inicia/para
./target/release/rde capture record start --source monitor # portal: tela/região
./target/release/rde capture record start --source window  # portal: janela
./target/release/rde capture record status

# Atalhos globais: inspeciona/planeja/instala sem sobrescrever nada
./target/release/rde capture hotkeys inspect
./target/release/rde capture hotkeys plan
./target/release/rde capture hotkeys install
./target/release/rde capture hotkeys install --screenshot-key Print --recording-key Mod+Shift+R
pila --check-config --config ~/.config/pila/config.toml
```

Exemplo do que o instalador grava em `~/.config/pila/config.toml` (o Pila
recarrega automaticamente ao salvar; o caminho do binário é o `current_exe`):

```toml
[bindings]
"Print" = "spawn /caminho/absoluto/rde capture screenshot"
"Mod+Shift+R" = "spawn /caminho/absoluto/rde capture record toggle"
```

As teclas desejadas ficam em `~/.config/rocket/rde/capture.ron` (`[hotkeys]`)
ou podem ser passadas com `--screenshot-key`/`--recording-key`. Se a tecla
escolhida já estiver mapeada (no config do usuário ou nos padrões do Pila), o
instalador aborta com os conflitos listados e **não altera o arquivo**.

No Control Center, os cartões **Capturar tela** e **Gravar tela** enviam
`Message::TakeScreenshot` / `Message::ToggleRecording`, que executam a
captura/gravação em `Task::perform` fora da thread da UI; o botão **Tela
inteira, região ou janela…** e o cartão **Captura** abrem o diálogo de opções.
Na barra, o indicador `REC` (pílula vermelha clicável) também reflete
gravações iniciadas pelo atalho global em outro processo, e a pílula
**Capturando…** dá feedback durante o screenshot.

O diálogo **Capturar e gravar** tem duas abas no estilo GNOME:
**Captura de tela** (Tela inteira, Região e lista de janelas do Pila, com
atualização e destaque da janela em foco) e **Gravar tela** (Tela ou região /
Janela, que abrem o seletor do portal ScreenCast; com uma gravação ativa,
mostra o estado, a pílula `REC` e o botão **Parar gravação**). O diálogo fecha
antes de capturar/gravar para não aparecer no PNG/WebM.

### Dependências e permissões (captura/gravação)

```bash
# Arch Linux: captura, codificação, portal e áudio do sistema
sudo pacman -S --needed grim slurp ffmpeg pipewire pipewire-pulse   xdg-desktop-portal xdg-desktop-portal-wlr libnotify

# Para compilar (além de base-devel/pkgconf/rustup/wayland/libxkbcommon)
sudo pacman -S --needed pipewire pkgconf clang
```

> Esses pacotes já estão no catálogo de `install-rde --install-deps`; os
> comandos acima servem apenas para instalação manual.

- `grim` é usado para screenshots (tela/janela) e `slurp` para a opção
  interativa de região (`slurp` + `grim -g`); `wl-clipboard` é opcional se o
  usuário quiser copiar para o clipboard (existe no config do Pila).
- `ffmpeg` precisa dos encoders `libwebp`, `libvpx`, `libvpx-vp9`, `libopus` e
  `libvorbis` (pacote do Arch inclui todos).
- `libpipewire-0.3`/headers (`pkg-config libpipewire-0.3`, `libspa-0.2`) são
  necessários no build para `lamco-pipewire`; o runtime usa PipeWire (ou
  PipeWire-Pulse) e `xdg-desktop-portal` com um backend que implemente
  ScreenCast (`pila`, `xdg-desktop-portal-wlr`, GNOME ou KDE). Para conferir o
  backend no Pila:

  ```bash
  cat ~/.config/xdg-desktop-portal/portals.conf   # ScreenCast=pila
  pila msg captures                              # capturas ativas
  ```

- **Nenhuma permissão em `/dev/input` é necessária**: os atalhos são do Pila,
  não há leitura de eventos de teclado (`evdev`) nem grupo `input`.
- `grim` usa a captura direta do compositor; no Pila, `[permissions] enforce =
  false` (padrão) permite a captura; com `enforce = true`, adicione uma regra
  `[[permission]]` permitindo `grim`/o binário `rde` conforme a documentação do
  Pila. O ScreenCast do portal mostra o seletor de monitor do compositor a
  cada início (o RDE usa `PersistMode::DoNot`).
- **Verificação**: o fluxo Wayland foi validado nesta máquina no **Pila
  0.12.1** (compositor + backend nativo `pila` do `xdg-desktop-portal`):
  `rde capture screenshot` pelo `grim`/`ext-image-copy-capture` e
  `rde capture record toggle` pelo Portal ScreenCast + PipeWire + `ffmpeg`
  (WebM VP9 + Opus com áudio do monitor e `-shortest`), conferido com
  `ffprobe`. O código foi desenhado para qualquer compositor Wayland com
  `xdg-desktop-portal` ScreenCast e `wlr-screencopy`/`ext-image-copy-capture`;
  **Sway/wlroots**, **GNOME/Mutter** e **KDE/KWin** não estavam instalados
  nesta máquina e devem ser verificados com o backend de portal correspondente
  (`xdg-desktop-portal-wlr`/`-gnome`/`-kde`) usando os mesmos comandos
  `rde capture screenshot` / `rde capture record toggle`, `status` e
  `ffprobe` no `.webm`.

## Logs

```bash
RUST_LOG=rde=debug cargo run -p rde-shell
```
