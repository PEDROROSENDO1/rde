# Arquitetura do RocketDesktop (RDE)

## Visão geral

O RDE é um ambiente desktop modular em Rust, executado sobre o compositor
`pila`/`rpila` (Wayland). O workspace separa dados, design system, integração
com o sistema e aplicativos, para que shell e apps compartilhem o máximo de
código sem acoplar UI a estado global.

```text
RocketDesktop/
├── apps/
│   ├── rde-shell/        # shell (headerbar, dock, launcher, control center)
│   ├── install-rde/      # instalador CLI
│   ├── rde-settings/     # Configurações: tema, papel de parede, monitores, áudio, energia, rede/Wi-Fi, Bluetooth, apps padrão, acessibilidade, conta, dock, barra e greeter
│   ├── rde-wallpaper/    # daemon de papel de parede por monitor (layer-shell + wl_shm + ffmpeg)
│   ├── rde-files/        # arquivos (locais, lixeira, discos, arquivos compactados, AppImage)
│   ├── rde-tasks/        # gerenciador de tarefas (processos, desempenho, inicialização, serviços systemd)
│   ├── rde-editor/       # editor de texto com abas e sessão persistente
│   ├── rde-terminal/     # terminal real (PTY + alacritty_terminal) com abas e tema persistente
│   ├── rde-polkit-agent/ # agente Polkit nativo (diálogo gráfico de autenticação)
│   ├── rde-greeter/      # tela de login (greetd/PAM, preview e menu de energia)
│   └── rde-lock/         # bloqueador de sessão nativo (ext-session-lock + PAM, visual do login)
├── crates/
│   ├── rde-core/         # dados/config/IPC — sem iced
│   ├── rde-ui/           # design system — sem lógica de OS
│   └── rde-platform/     # integração com compositor/OS — sem iced
├── extra/                # assets de sessão, .desktop, greetd, systemd
├── docs/
└── Cargo.toml            # workspace + perfis
```

## Camadas e dependências

### `rde-core` — domínio

Não depende de `iced` nem do compositor. Contém:

- `theme`: `ThemeTokens` (cores, raios, espaçamento, tipografia);
- `config`: `RdeConfig` (dock, headerbar, autoclick, apps fixados, tema) com
  escrita atômica em `~/.config/rocket/rde/config.ron`;
- `app`: catálogo de aplicativos `.desktop` (descoberta via `xdg`, parsing,
  field codes de `Exec`, lançamento, truncamento com `unicode-width`).

Regra: qualquer lógica que possa ser testada sem GPU fica aqui.

### `rde-ui` — design system

Depende de `iced` e `iced-shadcn`, nunca do compositor. Contém:

- `theme::RdeTheme`: converte `ThemeTokens` na paleta do `iced-shadcn`;
- `fonts`: fontes empacotadas (Inter/Geist) e helpers;
- `icons`: ícones SVG + resolução de ícones reais via `freedesktop-icons`
  (cache em memória);
- `style`: estilos de superfície (barra, dock, popover, card, tile);
- `components/`: submódulos `controls` (botões, pílulas, divisores, cards,
  sliders), `app_tile` (tile/ícone de app), `menu` (`menu_item`,
  `menu_divider`, `popover_header`). API pública: `bar_pill`, `status_pill`,
  `icon_pill`, `workspace_pill`, `app_tile`, `app_icon_resolved`,
  `divider`/`divider_sized`, `metric`, `subtle_card`, `icon_badge`,
  `text_button`, `wide_action_button`, `progress_bar`, `scrim`,
  `text`/`strong`, `menu_item`/`menu_divider`/`popover_header`.

Regra: shell e apps **não** criam botões/tooltips crus; usam os componentes.

### `rde-platform` — sistema/compositor

Integração com `pila`, hardware e utilitários do sistema, sem `iced` para
permanecer testável e reutilizável pelo instalador e por ferramentas CLI:

- `battery` — leitura de `/sys/class/power_supply` e histórico;
- `network` — dispositivos, conexões salvas e Wi-Fi via `nmcli` (senha por
  stdin); liga/desliga rádio, escaneia, conecta/desconecta/ativa/desativa e
  esquece conexões;
- `bluetooth` — adaptador e dispositivos via `bluetoothctl` (BlueZ): ligar,
  detectável, pareável, varredura, parear/confiar, conectar/desconectar e
  remover;
- `power` — bateria, brilho (`/sys/class/backlight` ou `brightnessctl`),
  perfis (`powerprofilesctl`) e ações de sessão/energia (`systemctl --no-block`
  e, para bloquear, `rde-lock` com fallback `loginctl lock-session`);
  capacidades reais de desligar/reiniciar/suspender/hibernar consultadas no
  logind via D-Bus (`Can*`) com fallback `/sys/power/state`/systemd;
- `idle` — worker Wayland isolado com `ext-idle-notify-v1` que converte os
  prazos de `screen` (`dim_after_secs`/`lock_after_secs`) em eventos
  `DimReached`/`LockReached`/`Resumed` para o shell; respeita inibidores de
  ociosidade;
- `lock` — estado do bloqueador nativo em `$XDG_RUNTIME_DIR/rde/lock.state`
  (PID, com lock de instância única), detecção de sessão bloqueada e
  lançamento destacado do `rde-lock`;
- `defaults` — aplicativos padrão XDG: lê o padrão via `xdg-mime` e atualiza
  `~/.config/mimeapps.list` de forma atômica preservando as demais seções;
- `account` — dados da conta atual (`getent passwd`/`id`), nome completo via
  `chfn` e senha via `chpasswd` por stdin, com elevação por `pkexec`;
- `cmd` — execução de comandos externos com timeout e captura de saída;
- `storage` — discos/pendrives/partições via `lsblk -J`; montagem e
  desmontagem via UDisks2 (`zbus`, sem senha para dispositivos removíveis no
  usuário local ativo graças à política Polkit do UDisks2), com fallback por
  `mount`/`umount` via `pkexec` e senha de `sudo` (stdin, sem armazenar senha);
  formatação (`wipefs`/`mkfs.*`) com elevação via `pkexec`/`sudo`;
- `archive` — compactação/extração de `.tar`, `.tar.gz`, `.tar.bz2`, `.tar.xz`,
  `.tar.zst`, `.zip` e `.7z` via `bsdtar`/libarchive com nível de compressão,
  e fallbacks `tar`/`unzip`/`zip`/`7z`;
- `vdisk` — discos virtuais SSH/SFTP: definições (`VirtualDisk`) persistidas
  em `~/.config/rocket/rde-files/config.ron` (sem senha), montagem sob demanda
  com `sshfs` em `$XDG_RUNTIME_DIR/rocket/rde-files/vdisks/<id>`, detecção de
  montagem via `/proc/self/mounts`, autenticação por chave/`ssh-agent` com
  fallback para `SSH_ASKPASS` (senha temporária `0600`, zerizada em memória e
  apagada ao desmontar) e desmontagem por `fusermount3` sem root;
- `thumbnail` — miniaturas 256 px para o `rde-files`: imagens com
  `image`/`fast_image_resize` (limite de bytes/dimensões/pixels), vídeos com
  `ffmpeg` (1 thread, timeout) e PDFs com `pdftoppm` (fallback `gs`); falhas
  retornam `Err` para degradação graciosa;
- `appimage` — leitura do `.desktop`/ícone embutidos (com cache em
  `~/.cache/rocket/rde/rde-files/appimages`), instalação em `~/.local/bin` +
  `~/.local/share/applications` + ícone no tema e execução com `chmod +x`;
- `status` — volume/brilho, capacidades de hardware e suporte a ações de
  energia (`PowerCapabilities`);
- `windows` — janelas via IPC do `pila`, com timeout;
- `capture` — screenshot Wayland (`grim` + WebP via `image`/`ffmpeg`) em
  `~/Pictures/screenshot_<timestamp>.webp`; alvos: tela inteira, região
  (`slurp` + `grim -g`) e janela (`grim -T <id>`);
- `recording` — gravação WebM VP8/VP9 + Opus/Vorbis via portal ScreenCast,
  PipeWire (`lamco-pipewire`) e `ffmpeg`, com estado/toggle cooperativo em
  `$XDG_RUNTIME_DIR/rde/` (`~/Videos/recording_<timestamp>.webm`); origem
  `Monitor` (tela/região) ou `Window` (janela) no `SelectSources`;
- `capture_config` — `~/.config/rocket/rde/capture.ron` (qualidade WebP,
  codecs, origem da gravação, fps, áudio, cursor e teclas desejadas);
- `nightlight` — modo luz laranja: mantém uma conexão Wayland viva com
  `wlr-gamma-control` enquanto o filtro está ativo, descobre/reconhece outputs e
  envia rampas RGB `u16` calculadas pela temperatura de cor (2000–6500 K). O
  worker recebe a temperatura efetiva do shell (ou `None`), que decide quando
  aplicar conforme o modo sempre ativo ou a janela programada no relógio local;
- `autoclick` — worker em thread própria com ponteiro virtual via `evdev` +
  `/dev/uinput` (eixos absolutos `ABS_X`/`ABS_Y`, `INPUT_PROP_POINTER` e
  botões esquerdo/direito/meio), funcionando em Wayland sem depender de
  protocolo do compositor. Dois modos: cliques contínuos (intervalo, jitter,
  cliques por ciclo, limite e contagem regressiva inicial) e script (executa
  os passos `move`/`click`/`wait`/`repeat` interpretados por
  `rde_core::parse_script`, com passo atual, conclusão e cancelamento). A
  posição absoluta é convertida para a faixa 0..=32767 conforme o tamanho
  lógico do output; no Pila atual isso corresponde ao primeiro output (em
  single-monitor, a tela inteira);
- `hotkeys` — leitura/inspeção de `~/.config/pila/config.toml` (`[bindings]`),
  detecção de conflitos (inclusive padrões do Pila) e instalação sem
  sobrescrever bindings existentes;
- `pila_blur` — lê e grava `[blur] strength` e `[blur] opacity` no
  `config.toml` do Pila (seção Desfoque e transparência em Aparência → Tema),
  preservando o restante do arquivo, migrando a regra `rde-dock` antiga e
  garantindo regras `rde-*` com `opacity = 1.0` para janelas e camadas;
- `ipc` — servidor/cliente Unix socket em `$XDG_RUNTIME_DIR/rde/shell.sock`
  para `rde toggle-launcher` alternar o Launchpad de fora do shell;
- `clipboard`/`clipboard_history` — cliente `ext_data_control_v1` sem foco
  (leitura/escrita e observação do clipboard) e persistência segura (`0600`) dos
  itens fixados do histórico; o shim local `vendor/clipboard_wayland` usa esse
  cliente nos apps iced com fallback para `smithay-clipboard`;
- `workspaces` — lista/troca de workspaces via `pila msg`;
- `process` — executável/casamento de janela e encerramento best-effort;
- `clock`/`watch` — streams de ticks e de mudanças de config/apps, da pasta
  aberta e de nós de dispositivos em `/dev`.

O shell consome esses streams e os converte em mensagens do iced; os módulos
`system/clock.rs` e `system/watch.rs` do shell são apenas adaptadores.

### `rde-shell` — superfícies

Processo único do shell. As superfícies são módulos independentes:

- `ui/top_bar.rs` — headerbar;
- `ui/dock.rs` — dock;
- `ui/launcher.rs` — grade de aplicativos;
- `ui/menu_bar.rs` — menus tradicionais (Arquivo/Editar/Exibir/Ajuda);
- `ui/dock_menu.rs` — menu de contexto dos apps da dock;
- `ui/animation.rs` — transições de abertura das superfícies;
- `ui/control_center.rs` — sliders de dispositivos (volume, microfone, brilho, bateria) e captura/gravação;
- `ui/popups.rs` — popovers de Wi-Fi/volume e o popup da bateria com perfis de energia;
- `ui/clipboard_popup.rs` — histórico de clipboard em memória (fixar só com permissão);
- `ui/autoclick.rs` — painel do AutoClick (modo cliques e modo script com editor, validação/resumo em tempo real, captura de coordenada em overlay fullscreen, iniciar/parar, intervalo, jitter, botão, cliques por ciclo e limite);
- `ui/capture_dialog.rs` — diálogo em abas de captura/gravação (tela inteira, região, janelas do Pila, origem do portal);
- `system/` — leitura de `/sys`, watcher de configuração.

`ui/` contém apenas views e DTOs: `message.rs` define `Message`/`MessageGroup`,
`model.rs` os tipos passivos (`TopBarView`, `DockView`, itens da dock, ações),
`text.rs` a formatação de data/hora. Estado e efeitos vivem em `shell/`
(`main.rs` só configura o alocador e chama `shell::run`):

- `shell/mod.rs` — fachada `Shell` (boot, subscription, roteamento de
  `update` por `MessageGroup` e visão geral);
- `shell/apps.rs` + `shell/identity.rs` — catálogo, ícones, execução/foco,
  identidade de app e lançamento/reconciliação;
- `shell/dock.rs` — itens, hover, arrasto, auto-hide (geometria única em
  `ui::dock::DockMetrics`);
- `shell/launcher.rs`, `shell/overlays.rs`, `shell/network.rs`,
  `shell/hardware.rs`, `shell/clipboard.rs`, `shell/windows.rs`,
  `shell/runtime.rs`, `shell/capture.rs`, `shell/autoclick.rs`, `shell/session.rs` — estado e handlers do respectivo
  componente; os overlays usam a máquina de estados `Overlay` (apenas uma
  superfície aberta por vez). `shell/session.rs` consome os eventos de
  inatividade (`rde-platform::idle`), alterna o overlay `WindowKind::Dim`
  (`rde-dim`, transparente a eventos) e observa `lock.state` para pausar os
  temporizadores enquanto `rde-lock` está ativo; o AutoClick grava o script com debounce e o
  Settings só altera `show_button`, preservando os demais campos nos dois
  sentidos; no modo script o overlay pede teclado `OnDemand` e na captura de
  coordenada usa `Exclusive` + input fullscreen;
- `capture_cli.rs` — subcomandos `rde capture screenshot|record|hotkeys|config`
  (atalhos do Pila e scripts), sem iniciar o iced;
- `shell/layer.rs` — superfícies layer-shell persistentes, input e teclado.

O modo padrão (`cargo run -p rde-shell`) é uma janela de preview. Com
`rde --layershell` (ou `RDE_LAYERSHELL=1`), o mesmo estado é montado em três
tipos de superfície via `iced_layershell::daemon`: barra superior, dock
ancorada e overlay/launcher persistentes (reaproveitados, com input e teclado
ligados só enquanto abertos).

## Design system e `iced-shadcn`

`iced-shadcn = "=0.5.1"` é usado para:

- tema (`Theme::from_parts`), botões (`button_content`, `icon_button`),
  tooltips, separadores e cards;
- estados de hover/pressed/foco consistentes em todos os apps.

O que é específico do RDE (pílulas da barra, tiles da dock, barras de
métrica, superfícies translúcidas) fica em `rde-ui`, sempre em cima do tema do
shadcn. Detalhes em [`UI.md`](UI.md).

## Configuração e robustez

- `config.ron` (em `~/.config/rocket/rde`) e `theme.ron` usam
  `temp + fsync + rename`; ambos são criados no primeiro boot para edição.
  O temporário tem nome único por processo/chamada, então shell e Settings
  podem gravar ao mesmo tempo sem colidir.
- Os aplicativos seguem o mesmo padrão em `~/.config/rocket/<app>/`:
  `rde-files/config.ron`, `rde-terminal/{config,theme}.ron` e
  `text-editor/{config,theme}.ron`. O editor ainda mantém o snapshot das abas
  abertas em `text-editor/cache/session.json`, restaurado ao reabrir o app
  (inclusive abas não salvas). A lista completa de arquivos e finalidades está
  em [`CONFIGS.md`](CONFIGS.md#aplicativos).
- Os dois arquivos têm `schema_version`. Arquivos antigos (sem o campo) são
  tratados como versão 0 e passam por `normalize()`: valores `NaN`/infinitos
  caem no padrão e tamanhos/margens/raios são limitados a faixas seguras.
- Gravações disparadas pela UI (histórico da bateria e apps fixados) rodam em
  `Task`, fora da thread da UI. O histórico de clipboard do shell guarda no
  máximo 10 itens só em memória (zerados ao descartar); apenas itens fixados
  vão para `clipboard_pins.ron` com permissão `0600`, e somente com a opção de
  segurança habilitada no Settings.
- O patch local `vendor/usvg` aceita `circle/ellipse` com raio zero sem aviso
  (ícones do tema como `org.gnome.DiskUtility.svg`) e `marker-*="none"`.
- `notify` observa `~/.config/rocket/rde` **e** os diretórios `applications` dos
  `XDG_DATA_HOME/DIRS`; instalar/remover um `.desktop` atualiza dock e launcher
  na hora, sem polling. O debounce tem teto de 1 s para não adiar uma rajada
  contínua indefinidamente.
- O catálogo de aplicativos é cacheado em `~/.cache/rocket/rde/apps.postcard`
  (`postcard`). O fingerprint inclui caminho, tamanho e `mtime` de cada
  `.desktop`, então o cache é invalidado sozinho quando algo muda. Entradas
  vazias e caches acima do limite são descartados.
- O catálogo é recarregado fora da thread da UI (`Task`) e os ícones são
  resolvidos em background com uma revisão monotônica; resultados de um
  catálogo antigo são descartados. O `view` só clona handles já prontos.
- O gráfico da bateria é reduzido uma vez por mudança do histórico (revisão
  monotônica), não a cada frame com o popover aberto.
- O relógio acorda alinhado ao limite do segundo (com segundos visíveis) ou do
  minuto (padrão): 1.440 wakeups/dia em vez de 86.400.
- A dock é derivada uma vez por mudança de estado (`catalog`/`config`/
  `running`/foco) e não a cada frame.
- A cada 1 s o shell consulta janelas, monitores e o workspace ativo do `pila`
  (`session::snapshot`); a reconciliação atualiza `running`, foco (`focused`) e
  o auto-hide da dock (uma janela visível do workspace atual cobrindo a área da
  dock a esconde; a faixa inferior de 8 px a revela, com atraso curto para não
  piscar).
- Quando o shell ganha foco (menu aberto) nenhuma janela aparece como focada;
  o app atual é mantido enquanto ainda estiver em execução.
- No modo layer-shell, a barra e a dock são superfícies layer-shell separadas;
  o Launchpad tem superfície própria abaixo da barra (com a dock desenhada
  dentro) e o overlay atende menus, Control Center, dock menu e diálogos.
- As superfícies da dock, do Launchpad e do overlay são persistentes: fechar
  um painel só limpa o conteúdo e desliga input/teclado via `SetInputRegion` e
  `KeyboardInteractivityChange`, evitando animação/ghost do compositor na
  remoção. A zona exclusiva é `DontCare` para o compositor não deslocar as
  superfícies pela área reservada da barra.
- As transições de abertura usam `ui/animation.rs`: curvas e durações
  diferentes por superfície, avançadas por um único `AnimTick` apenas enquanto
  alguma está ativa.
- Apps com `Terminal=true` são abertos em `$TERMINAL` (ou no primeiro emulador
  encontrado no `PATH`).
- `tracing` com `RUST_LOG` (ex.: `RUST_LOG=rde=debug`).
- Tokens são `serde` + `ron`, com testes de round-trip em `rde-core`.

## Agente Polkit (`rde-polkit-agent`)

O shell sobe `rde-polkit-agent` (binário irmão ou no `PATH`) no início da
sessão. O agente se registra no polkitd como `unix-session` (via
`$XDG_SESSION_ID`/logind) no objeto `org.freedesktop.PolicyKit1.AuthenticationAgent`
e, a cada `BeginAuthentication`, mostra o diálogo de senha numa superfície
`Layer::Overlay` full-screen do iced_layershell (sem decoração, sem aparecer na
dock como app; em X11/sem layer-shell cai para uma janela sem bordas).
A senha vai para o helper oficial `polkit-agent-helper-1` pelo socket
`/run/polkit/agent-helper.socket` (PAM + resposta ao polkitd), com fallback
para o helper setuid em versões antigas. Assim `pkexec`, UDisks2 e qualquer
outro cliente Polkit exibem o diálogo gráfico do RDE; `rde-polkit-agent --check`
testa o registro sem abrir janela. `RDE_DISABLE_POLKIT_AGENT=1` desliga o
auto-start no shell.

## Tela de login (`rde-greeter`)

O greeter autentica via IPC do `greetd` em `$GREETD_SOCK`, encerra com código 0
após `start_session` e tem menu de energia no canto inferior direito (popup
para cima) guiado pelas capacidades reais do logind/systemd. O wrapper
`extra/greetd/rde-greeter-session` preserva `GREETD_SOCK` e usa
`pila --quit-with-command`, e o instalador adiciona a regra Polkit do usuário
`greeter`. O preview aberto pelo Settings força `RDE_GREETER_PREVIEW=1`, remove
`GREETD_SOCK` e pode ser fechado com `Esc` sem travar. Detalhes, causas do bug
e checklist de teste em [`docs/GREETER.md`](GREETER.md).

## Bloqueio de sessão (`rde-lock`)

O `rde-lock` é um cliente Wayland próprio sobre `ext-session-lock-v1` (SCTK
0.20) que mantém os aplicativos da sessão vivos. Ao ser iniciado, registra seu
PID em `$XDG_RUNTIME_DIR/rde/lock.state`, pede a trava ao compositor e cria uma
superfície de bloqueio por saída, renderizando por software (`tiny-skia` +
`cosmic-text`) o mesmo layout de `rde-greeter`: imagem de fundo com
escurecimento, relógio/data, avatar circular com inicial, nome do usuário,
campo de senha arredondado, botão de destaque e mensagens de status. O fundo
composto, os textos (pixmaps pequenos) e o `SwashCache` ficam em cache; quando
o compositor oferece `Abgr8888`/`Xbgr8888` (como o Pila), o desenho vai direto
para o buffer `wl_shm` e cada digitação/hover/relógio atualiza só o retângulo
sujo correspondente (com fallback de cena RGBA + troca de canais para
compositores só com `Argb8888`). Reutiliza
`GreeterConfig::load_for_greeter()` e os tokens de tema de `rde-core`, então
as preferências de visual da tela de login valem também para o bloqueio.

A digitação é limitada às teclas necessárias (texto, Backspace, Enter, Esc e
Ctrl+U) e a autenticação roda em thread separada via PAM
(`rde-platform` apenas fornece o estado/lançamento; o FFI fica em
`apps/rde-lock/src/auth.rs`): serviço `rde-lock` quando
`/etc/pam.d/rde-lock` existe (instalado em modo sistema), com fallback para
`login`/`system-auth`. Em caso de acerto, o processo solta a trava, remove o
estado e encerra; o shell detecta a mudança, reativa a tela normal e reinicia
os temporizadores de inatividade. O bloqueio manual vem do menu de energia do
shell (ação **Bloquear**, sem confirmação), do botão **Bloquear** em
`rde-settings` (`PowerAction::Lock`) ou do evento `LockReached` do worker de
inatividade.

## Instalador

`apps/install-rde` gera exatamente `target/release/install-rde`.

Características:

- independente de iced/compositor (`clap` + `anyhow`) e com testes unitários
  de resolução de caminhos, plano de instalação e relatório de dependências;
- modos: usuário (`~/.local`, respeitando `XDG_DATA_HOME`), sistema
  (`/usr/local`, exige root) e `--prefix`;
- instala binários presentes (`rde`, `rde-settings`, `rde-files`, `rde-tasks`,
  `rde-terminal`, `rde-editor`, `rde-polkit-agent`, `rde-greeter`, `rde-lock`,
  ...) de forma atômica (temporário no mesmo diretório +
  permissões + rename), permitindo sobrescrever binários em execução sem
  `ETXTBSY`; no modo sistema, instala também `/etc/pam.d/rde-lock` (serviço
  `auth`/`account` incluindo `system-auth`) usado pelo bloqueador;
- instala sessão Wayland (`extra/rde-session`, `extra/desktop/rde.desktop`) e
  os `.desktop` de apps presentes, reescrevendo o `Exec=` para o caminho
  absoluto do binário instalado (essencial em `--user`/`--prefix`);
- o shell também pede blur no fundo do Launchpad (`namespace = "rde-launcher"`),
  cuja superfície cobre toda a área abaixo da barra superior;
- atualiza `~/.config/pila/config.toml` para o RDE: aponta `launcher` para
  `<prefixo>/bin/rde toggle-launcher`, migra bindings `snap <direção>` para
  `snap-toward <direção>` e remove `penguimde` do `autostart` legado,
  preservando comentários e o restante do arquivo (sob `sudo`, usa o usuário
  original e ajusta a posse);
- `--dry-run`, `--yes`, `--uninstall`, `--no-desktop`, `--check-deps` e
  `--install-deps` (alias `--install-packages`);
- `--uninstall`, `--check-deps` e `--install-deps` não exigem o repositório;
  desinstalar preserva `~/.config/rocket`, caches e AppImages instalados pelo
  `rde-files` (e não remove pacotes do sistema);
- instalação automática de dependências no Arch Linux: o catálogo
  `ARCH_PACKAGE_GROUPS` cobre base gráfica/compilação, sessão/login/captura,
  áudio/vídeo/energia, Polkit/discos/formatos, arquivos/compressão/discos
  virtuais (incluindo `sshfs`, `openssh` e `fuse3`) e configurações do
  sistema. Antes de instalar os arquivos, o instalador consulta `pacman -Qq`,
  mostra os pacotes ausentes, pergunta no terminal (ou instala direto com
  `--yes`) e executa `pacman -S --needed --noconfirm`, elevando com
  `sudo`/`pkexec` quando necessário. `--install-deps` executa apenas essa
  etapa; `--dry-run` mostra o comando. `pila`/`rpila` e drivers Vulkan
  específicos do hardware não são pacotes oficiais e ficam fora do catálogo;
- o daemon `rde-wallpaper` é instalado junto e iniciado pelo shell quando há
  papel de parede personalizado configurado;
- relatório de dependências de runtime (`pila`, `polkit`/helper do agente,
  `udisks2`, `sshfs`/`openssh`/FUSE, `bsdtar`/libarchive ou tar/zip/7z,
  `lsblk`/`mount`/`umount`, `pkexec`/`sudo`, `mkfs.*`, FUSE/AppImage,
  `xdg-open`/`gio`, miniaturas com `ffmpeg`/`pdftoppm`/`gs`, ferramentas de
  rede/Bluetooth/energia/captura), exibido em `--check-deps` e como avisos
  após instalar; no Arch Linux os pacotes correspondentes vêm do catálogo do
  `ARCH_PACKAGE_GROUPS` (incluindo `libarchive`, `unzip`, `zip`, `p7zip`,
  `tar`, `gzip`, `bzip2`, `xz`, `zstd`, `dosfstools`, `exfatprogs`,
  `ntfs-3g`, `e2fsprogs`, `btrfs-progs`, `fuse2`/`fuse3`, `sshfs`, `openssh`,
  `xdg-utils`, `glib2`, `ffmpeg`, `poppler`, `ghostscript`, `grim`, `slurp`,
  `networkmanager`, `bluez`, `pipewire`, `greetd` e `pam`).

Build completo:

```bash
cargo build --release --workspace
```

Saídas esperadas:

```text
target/release/rde
target/release/rde-polkit-agent
target/release/rde-settings
target/release/rde-files
target/release/rde-tasks
target/release/rde-greeter
target/release/rde-lock
target/release/rde-wallpaper
target/release/install-rde
```

## Papel de parede, monitores e áudio

- **Papel de parede** (`rde-platform::wallpaper` + `apps/rde-wallpaper`): o
  arquivo escolhido é copiado para
  `~/.local/share/rocket/rde/wallpapers/originals/` e nunca é modificado.
  Versões derivadas para o tamanho físico de cada monitor ficam em
  `~/.cache/rocket/rde/wallpapers/<hash>/<LxA>-<modo>.*`. O daemon abre uma
  superfície layer-shell `Background` (exclusive zone `-1`) por output e
  desenha pixels via `wl_shm`; animações (GIF/AVIF animados, WebM/MP4) são
  reproduzidas por um `ffmpeg` por saída. Ao mudar a resolução, o configure da
  superfície gera o cache novamente a partir do original.
- **Monitores** (`rde-platform::monitors` + `outputs`): cliente curto de
  `wlr-output-management` v4 para listar modos/taxas e aplicar resolução, taxa e
  liga/desliga. A página de Configurações envia a configuração e reinicia o
  daemon de papel de parede para redimensioná-lo.
- **Áudio** (`rde-platform::audio`): consulta e altera dispositivos/volumes via
  `pactl` (PipeWire-Pulse/PulseAudio); o Control Center também usa
  `rde-platform::status` para volume do sink e do microfone, com botões
  rápidos de volume do microfone no card de volume.
- **Energia, rede, Bluetooth, apps padrão e conta**: páginas próprias em
  `rde-settings` apoiadas em `rde-platform::{power, network, bluetooth,
  defaults, account}`. Ações destrutivas (energia, esquecer conexão, remover
  dispositivo Bluetooth) pedem confirmação na própria página; operações que
  exigem root usam `pkexec` e o agente Polkit do RDE.
- **Acessibilidade / luz laranja**: a página edita `config.ron` (`night_light`:
  ativação, temperatura 2000–6500 K, sincronizar com relógio, início/término em
  `HH:MM`) e valida os horários antes de salvar, incluindo intervalos que
  atravessam a meia-noite e início igual ao término (24 h). O shell aplica o
  estado a cada tick de relógio/minuto e em `ConfigChanged` através do worker
  `rde-platform::nightlight`; o filtro continua ativo com o Settings fechado e
  cobre todos os outputs via `wlr-gamma-control` (bare metal).

## Perfis de build

- `release`: `opt-level = 3`, LTO fat, 1 CGU, `panic = "abort"`, `strip`;
- `profiling`: herda release, LTO thin e símbolos para `dhat`/`perf`;
- `dev`: `opt-level = 1` no workspace e `3` nas dependências.

O toolchain é fixado em `rust-toolchain.toml` (Rust 1.100.1). O CI em
`.github/workflows/ci.yml` roda `fmt --check`, `clippy -D warnings`,
`test --workspace` e `build --release --workspace`.

## Próximos passos

1. ✅ Barra/dock layer-shell e workspaces via `pila`.
2. Control Center event-driven (`zbus`: UPower, NetworkManager, logind) no
   lugar de polling e subprocessos.
3. Multi-monitor no layer-shell (hoje usa o output ativo).
4. ✅ `rde-settings` (tema, dock e barra superior) e ✅ `rde-files`
   (navegação por mouse e teclado, locais XDG/Lixeira, busca, grade/lista,
   criar/renomear, copiar/recortar/colar, lixeira freedesktop, watcher da pasta,
   página de dispositivos com discos/partições/pendrives, montar/desmontar e
   formatação em vários sistemas de arquivos, compactação/extração com nível
   de compressão e suporte a AppImage com ícone, execução e instalação no
   Launchpad), ambos usando `rde-ui` e `rde-platform`. Falta `rde-greeter`
   (ainda stub sem `Cargo.toml`).
5. Cache persistente de ícones e benchmarks contínuos.
