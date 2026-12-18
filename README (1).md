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
  Nautilus/Dolphin); e `pkexec`/`sudo` para formatar e como fallback de
  montagem quando o UDisks2 não estiver disponível;
- para papel de parede animado/vídeos e AVIF: `ffmpeg`/`ffprobe` (imagens
  estáticas comuns não exigem ffmpeg);
- para o áudio do Control Center e de Configurações: `pipewire-pulse` (ou
  PulseAudio) com `pactl`, ou `wireplumber`/`wpctl`;
- para as seções de sistema de Configurações: `networkmanager` (`nmcli`) para
  Rede e Wi-Fi, `bluez`/`bluez-utils` (`bluetoothctl`) para Bluetooth,
  `power-profiles-daemon` (`powerprofilesctl`, opcional) para perfis de
  energia, `xdg-utils` (`xdg-mime`) para ler os aplicativos padrão, e
  `shadow` (`chfn`/`chpasswd`) com `polkit`/`pkexec` para alterar nome e senha
  da conta.

### Dependências no Arch Linux

```bash
# Base para compilar/executar (GPU: instale também vulkan-intel,
# vulkan-radeon ou vulkan-swrast conforme o hardware)
sudo pacman -S --needed base-devel pkgconf rustup wayland libxkbcommon \
  systemd-libs mesa

# Polkit + UDisks2 (diálogo gráfico do RDE e montagem sem senha)
sudo pacman -S --needed polkit udisks2 util-linux

# rde-files: compactação, AppImage e abrir arquivos
sudo pacman -S --needed libarchive unzip zip p7zip tar gzip bzip2 xz zstd \
  fuse2 fuse3 xdg-utils glib2

# rde-files: formatar discos (todos opcionais, conforme o formato desejado)
sudo pacman -S --needed e2fsprogs btrfs-progs dosfstools exfatprogs ntfs-3g

# Opcionais do shell (volume, rede) e Configurações (áudio, papel de parede,
# energia, Bluetooth, apps padrão e conta)
sudo pacman -S --needed pipewire pipewire-pulse wireplumber networkmanager \
  bluez bluez-utils power-profiles-daemon ffmpeg xdg-utils shadow polkit
```

O `install-rde --check-deps` informa o que está faltando e sugere o pacote
correspondente. O `rde-polkit-agent` já é compilado junto do workspace e
instalado pelo `install-rde`; ele não cria entrada `.desktop` porque aparece
como um diálogo overlay do sistema, não como um aplicativo.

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

## Instalador (`install-rde`)

O `install-rde` é independente de `iced`/compositor e instala os binários presentes em `target/release` (`rde`, `rde-settings`, `rde-files`, `rde-polkit-agent`, `rde-greeter`, `rde-wallpaper`), a sessão Wayland (`extra/rde-session`), o wrapper do greeter (`extra/greetd/rde-greeter-session`) e os arquivos `.desktop`.

### Como funciona

- **Escopos de instalação**:
  - **Sistema** (padrão, `/usr/local`, exige `sudo`): instala sessões Wayland em `/usr/share/wayland-sessions` (onde GDM/SDDM/`greetd` procuram). Se detectar `rde-greeter`, `greetd`, `pila`/`rpila` e o usuário `greeter` no sistema, **configura automaticamente** `/etc/greetd/rde-greeter.toml`, `/etc/greetd/config.toml` (fazendo backup do anterior), `/etc/rde` e o grupo `video` para o usuário `greeter`.
  - **Usuário** (`--user`, `~/.local`, sem root): respeita `XDG_DATA_HOME` e não altera `/etc/greetd`.
  - **Prefixo customizado** (`--prefix <DIR>`): instala tudo sob o diretório informado.
- **Instalação atômica**: grava em arquivo temporário no mesmo diretório e faz `rename`, permitindo atualizar binários em execução sem falhar (`ETXTBSY`).
- **Caminhos absolutos nos `.desktop`**: reescreve `Exec=` com o caminho absoluto do binário instalado, funcionando mesmo quando o `PATH` da sessão não inclui o diretório de instalação.
- **Remoção limpa**: `--uninstall` remove apenas os arquivos instalados pelo `install-rde`; configurações em `~/.config/rocket`, `/etc/rde/greeter.ron`, caches e AppImages instalados pelo `rde-files` são preservados.

### Opções

| Opção | Descrição |
| --- | --- |
| `--user` | Instala apenas para o usuário atual em `~/.local` (sem root). |
| `--prefix <DIR>` | Instala em um prefixo arbitrário (ex.: `/opt/rde`). Conflita com `--user`. |
| `--reinstall`, `--update` | Recompila o workspace (`cargo build --release --workspace`) e reinstala todos os arquivos atualizados. Sob `sudo`, executa o `cargo` como o usuário original (`SUDO_USER`). |
| `-y`, `--yes` | Pula a pergunta de confirmação interativa e instala direto. |
| `--dry-run` | Exibe o plano de instalação/remoção sem alterar nada no sistema. |
| `--uninstall` | Remove os arquivos instalados no escopo escolhido. |
| `--no-desktop` | Não instala `rde-session`, `.desktop` nem configura `/etc/greetd`. |
| `--check-deps` | Verifica dependências de tempo de execução (`pila`, `bsdtar`, `lsblk`, `mkfs.*`, `udisks2`, `polkit`, etc.) e sai. |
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

# Conferir dependências de tempo de execução
./target/release/install-rde --check-deps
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

## Logs

```bash
RUST_LOG=rde=debug cargo run -p rde-shell
```
