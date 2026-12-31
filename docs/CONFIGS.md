# Configuração

O RocketDesktop tem duas camadas de configuração:

- **`~/.config/rocket/rde/config.ron`** — dock, HeaderBar, apps fixados e modo
  do tema (lido por `rde-core::RdeConfig`; mudanças são recarregadas em tempo
  real pelo watcher).
- **`~/.config/pila/config.toml`** — compositor (Pila). Regras de janela/camada
  e animações do próprio compositor.

## Shell (`config.ron`)

```ron
(
    schema_version: Some(1),
    theme_mode: Dark,
    dock: (
        icon_size: 46.0,
        magnify: true,
        show_running_indicators: true,
        margin: 10.0,          // margem entre a dock e a borda da tela
    ),
    top_bar: (
        height: 32.0,
        show_clock: true,
        show_seconds: false,
        show_battery: true,
        show_volume: true,
        show_network: true,
    ),
    pinned_apps: ["penguimde-files", "org.gnome.Terminal"],
    // Histórico de clipboard: só memória por padrão; pins em disco exigem
    // allow_pinned_storage e o aviso de segurança aceito no Settings.
    clipboard: (
        show_history: false,
        allow_pinned_storage: false,
    ),
    // Ordem da grade principal do Launchpad: IDs de apps ou "folder:<id>".
    launchpad_order: ["penguimde-files", "folder:pasta-123", "org.gnome.Terminal"],
    wallpaper: (
        // Cópia do original em ~/.local/share/rocket/rde/wallpapers/originals
        source: Some("/home/usuario/.local/share/rocket/rde/wallpapers/originals/original.png"),
        fit: Fill,             // Fill, Fit, Stretch ou Center
        original_name: Some("foto.jpg"),
    ),
    night_light: (
        enabled: false,        // modo luz laranja ligado
        sync_clock: false,     // seguir a programação horária abaixo
        start_time: "19:00",   // início local (HH:MM, 24 h)
        end_time: "07:00",     // término local (HH:MM, 24 h)
        temperature_k: 3000,   // 2000 (mais laranja) a 6500 (quase neutra)
    ),
    screen: (
        dim_after_secs: 120,   // 0 = nunca escurecer
        lock_after_secs: 300,  // 0 = nunca bloquear
    ),
)
```

Campos ausentes usam o padrão e valores fora da faixa são normalizados ao
carregar/salvar. `launchpad_order` é mantido pelo arrasto na grade do
Launchpad; itens fora da lista continuam aparecendo no fim (pastas antes dos
apps).

### Histórico de clipboard (`clipboard`)

`show_history` exibe o ícone de clipboard na headerbar e captura até 10 textos
copiados. Esses itens ficam **somente na memória** do shell (nunca em arquivo)
e são zerados ao sair do histórico. `allow_pinned_storage` permite que itens
fixados manualmente pelo popup sejam gravados em
`~/.config/rocket/rde/clipboard_pins.ron` (texto puro, permissão `0600`) para
sobreviver à próxima sessão; a página **Clipboard** do Settings mostra o aviso
de segurança e desliga essa permissão (removendo o arquivo) quando o histórico
é desativado. Sem o consentimento, o botão de fixar não aparece e nenhum
conteúdo é salvo em disco. O shell lê o clipboard via `ext_data_control_v1`
(sem depender de foco); nos apps iced, o `clipboard_wayland` local faz o mesmo
com fallback para `smithay-clipboard`.

### Aparência da dock e efeitos globais de blur

A página **Aparência → Dock** de `rde-settings` controla o tamanho dos ícones,
a margem e os itens de comportamento da dock. O fundo da dock e o fundo do
**Launchpad** usam o desfoque do Pila (`ext-background-effect-v1`).

A aba **Aparência → Tema** (seção **Desfoque e transparência**) ajusta o
desfoque e a opacidade de **todas as superfícies com blur do sistema** (dock,
Launchpad, painéis e janelas que pedem blur ou têm blur forçado por regra):

- **Opacidade dos elementos com blur** — 10% a 100% (padrão 72%).
- **Intensidade do desfoque** — 0% a 100% (padrão 50%; 0% desliga o blur).

Os dois valores ficam na seção global `[blur]` de `~/.config/pila/config.toml`:

```toml
[blur]
strength = 0.5
opacity = 0.72
```

O `rde-settings` preserva comentários e o restante do `config.toml` ao gravar
esses campos e remove qualquer `blur-strength` antigo da regra específica
`namespace = "rde-dock"` da versão anterior. O Pila recarrega o arquivo e
redesenha todas as superfícies com blur na hora. Regras individuais
`[[window-rule]]`/`[[layer-rule]]` ainda podem sobrescrever `opacity` e
`blur-strength` para uma janela ou camada específica.

O RDE mantém automaticamente no `config.toml` regras `rde-*` com
`opacity = 1.0` para janelas e camadas (dock, Launchpad, overlays). Assim o
Pila não apaga ícones e textos junto com o fundo: a transparência global é
aplicada pelo próprio RDE apenas no fundo translúcido das superfícies que
usam blur.

### Papel de parede

Normalmente o `wallpaper` é preenchido pela página **Papel de parede** de
`rde-settings`; editar à mão só é necessário para scripts. O campo `source`
aponta para o original preservado, não para o arquivo escolhido pelo usuário.
O daemon `rde-wallpaper` (iniciado pelo shell e por `rde-settings`) gera, a
partir desse original, uma versão no tamanho físico de cada monitor em
`~/.cache/rocket/rde/wallpapers/<hash>/<LARGURAxALTURA>-<modo>.*` e desenha uma
superfície layer-shell `Background` por monitor. Se a resolução mudar, o cache
é derivado de novo do original — nunca há upscale de uma versão reduzida.

- Imagens estáticas (PNG, JPEG, WebP, BMP, TIFF, GIF/AVIF de um quadro) viram
  PNG no tamanho exato da tela.
- GIF/AVIF animados e vídeos (WebM, MP4, MOV, MKV, M4V) são recodificados por
  `ffmpeg` para MP4 (H.264/yuv420p) no tamanho da tela e reproduzidos pelo
  daemon via `ffmpeg` em canal de quadros crus.
- AVIF estático usa `ffmpeg` para decodificar; os demais formatos de imagem
  usam a crate `image`.
- Sem `wallpaper.source`, o fundo padrão do compositor continua valendo.

### Modo luz laranja (`night_light`)

A página **Acessibilidade** de `rde-settings` edita o bloco `night_light`:
ligar/desligar o modo luz laranja, ajustar a intensidade (2000–6500 K), ativar
**Sincronizar com o relógio** e programar os horários de início e término
(`HH:MM`, 24 h). O shell reage ao `config.ron` em tempo real e mantém uma
conexão `wlr-gamma-control` viva com o compositor enquanto o filtro está ativo;
fechar o Settings não desliga o filtro.

Regras da programação (relógio local, avaliada a cada minuto):

- `start_time < end_time`: ativo de `start_time` até `end_time` (inclusive o
  início, exclusive o término), no mesmo dia;
- `start_time > end_time`: atravessa a meia-noite (ex.: `19:00` → `07:00`);
- `start_time == end_time`: janela de 24 h (sempre ativo no modo sincronizado);
- com `sync_clock = false` e `enabled = true`: ativo o tempo todo.

Horários inválidos são rejeitados pela interface com mensagem de erro e não
substituem os últimos horários válidos. No carregamento, valores fora da faixa
são normalizados (`temperature_k` para 2000–6500 e horários para `HH:MM`). O
filtro depende do protocolo `wlr-gamma-control` do Pila e só altera o gamma em
sessões com acesso ao DRM (bare metal); em sessões aninhadas o compositor pode
recusar a rampa e a tela permanece sem filtro.

### Tela e bloqueio por inatividade (`screen`)

A página **Energia** de `rde-settings` edita o bloco `screen` (seção **Tela e
bloqueio por inatividade**), com as opções **Nunca**, 15 s, 30 s, 1 min, 2 min,
5 min, 10 min, 15 min, 30 min, 1 h e o valor atual quando personalizado à mão.
`dim_after_secs` controla o escurecimento (camada preta translúcida sobre o
desktop, sem bloquear nem capturar entrada) e `lock_after_secs` controla o
bloqueio da sessão; ambos usam segundos sem teclado, mouse ou toque e aceitam
até 86400 s. `0` significa **Nunca** e desliga apenas o comportamento
correspondente.

O shell acompanha a inatividade pelo protocolo `ext-idle-notify-v1` do
compositor (respeitando inibidores de ociosidade) e aplica mudanças de
`config.ron` na hora. Quando o bloqueio dispara, ou pelo menu de energia /
botão **Bloquear** do Settings, o shell inicia o `rde-lock`; ele cobre todas as
saídas via `ext-session-lock-v1` com o mesmo visual de `rde-greeter` (fundo,
relógio, avatar, nome e campo de senha) e autentica a senha do usuário atual
via PAM (`/etc/pam.d/rde-lock`, com fallback para `login`/`system-auth`). Os
aplicativos abertos continuam rodando; ao desbloquear, a sessão volta ao
estado anterior e os temporizadores de inatividade são reiniciados. O estado do
bloqueador fica em `$XDG_RUNTIME_DIR/rde/lock.state` (PID) e é observado pelo
shell.

## Captura de tela e gravação (`capture.ron`)

As preferências de screenshot/gravação ficam em um arquivo separado,
`~/.config/rocket/rde/capture.ron` (ou `$XDG_CONFIG_HOME/rocket/rde/capture.ron`),
para que os comandos `rde capture ...` funcionem sem iniciar o shell. Ausente
ou inválido, os padrões abaixo são usados; os valores são normalizados ao
carregar (qualidade WebP 0–100, fps 1–120, CRF 0–63 etc.):

```ron
(
    screenshot: (
        lossless: false,       // true = WebP sem perdas (VP8L, ignora quality)
        quality: 90,           // WebP com perdas (0–100)
        include_cursor: true,  // grim -c
    ),
    recording: (
        video_codec: Vp9,      // Vp9 (libvpx-vp9) ou Vp8 (libvpx)
        audio_codec: Opus,     // Opus (libopus) ou Vorbis (libvorbis)
        source: Monitor,       // Monitor (tela/região) ou Window (janela) no portal
        audio: true,           // áudio do monitor padrão via pactl/.monitor
        fps: 30,               // 1–120
        quality: 32,           // CRF 0–63 (menor = melhor)
        video_bitrate_kbps: 6000,
        audio_bitrate_kbps: 128,
        include_cursor: true,  // CursorMode::EMBEDDED no portal ScreenCast
    ),
    hotkeys: (
        screenshot: "Print",       // tecla desejada no Pila
        recording: "Mod+Shift+R",  // tecla desejada no Pila
    ),
)
```

- Destinos: `~/Pictures/screenshot_<timestamp>.webp` (ou `XDG_PICTURES_DIR`) e
  `~/Videos/recording_<timestamp>.webm` (ou `XDG_VIDEOS_DIR`), com timestamp
  local `AAAAMMDD-HHMMSS` e sufixo numérico se o arquivo já existir.
- Alvos de screenshot: tela inteira (`grim`), região interativa
  (`rde capture screenshot --region` ou o diálogo do Control Center, usando
  `slurp` + `grim -g`) ou janela (`--window <id>` / lista de janelas do Pila,
  usando `grim -T <id>`). `recording.source` define a origem padrão pedida ao
  portal (`Monitor` = tela/monitor/região, `Window` = janela); o seletor do
  portal do Pila escolhe o alvo concreto a cada início.
- `rde capture config show|init|path` mostra/cria o caminho e o conteúdo
  padrão.
- Os atalhos globais **não** são lidos do `capture.ron` pelo compositor: o
  instalador `rde capture hotkeys install` lê `hotkeys.screenshot`/`hotkeys.recording`
  e grava em `~/.config/pila/config.toml` (`[bindings]`) comandos
  `spawn <caminho-do-rde> capture screenshot` e
  `spawn <caminho-do-rde> capture record toggle`.
- O instalador lê primeiro o `config.toml` do Pila, detecta as teclas já
  mapeadas (config do usuário + padrões do Pila quando `default-bindings = true`)
  e **nunca sobrescreve** um binding existente; em conflito ele lista quem
  ocupa a tecla e não grava nada. Use `hotkeys inspect`/`hotkeys plan` para
  conferir, `--dry-run` para simular e `--screenshot-key`/`--recording-key`
  (ou edite `hotkeys` no `capture.ron`) para escolher outra combinação.
- O Pila recarrega o `config.toml` ao salvar; valide com
  `pila --check-config --config ~/.config/pila/config.toml`.
- A gravação usa o portal ScreenCast do compositor (`xdg-desktop-portal`; no
  Pila, backend nativo), PipeWire e `ffmpeg`; o screenshot usa `grim`
  (`wlr-screencopy`) e `ffmpeg`/`image` para WebP. Não há fallback X11.
- Estado da gravação em andamento fica em `$XDG_RUNTIME_DIR/rde/recording.state`
  (PID/caminho) e a parada cooperativa em `recording.stop`; o indicador `REC`
  do shell lê esse estado periodicamente.
- No Control Center, o cartão **Captura** reúne os atalhos **Capturar tela** e
  **Gravar tela** e o botão **Tela inteira, região ou janela…**, que abre o
  diálogo de opções (`Overlay::CaptureOptions`) em duas abas (Captura de tela /
  Gravar tela). A aba de captura lista tela inteira, região e janelas abertas
  do Pila (com botão **Atualizar** e destaque da janela em foco); a de gravação
  oferece tela/região ou janela e, com gravação ativa, o botão **Parar
  gravação**. O overlay é fechado antes da captura para não entrar no arquivo.

## Aplicativos

Cada aplicativo do RDE mantém sua configuração no próprio diretório dentro de
`~/.config/rocket/<app>/` (ou `$XDG_CONFIG_HOME/rocket/<app>/` quando
`XDG_CONFIG_HOME` está definido). Os arquivos são gravados de forma atômica
(`temp + fsync + rename`) e, quando ausentes, são criados com os valores
padrão no primeiro boot.

### Editor de texto (`rde-editor`)

O editor usa o diretório `~/.config/rocket/text-editor/`:

- **`config.ron`** — preferências do editor. Contém `schema_version` e
  `theme_mode` (`Dark` ou `Light`). É criado no primeiro boot herdando o modo
  de tema do shell; alternar o tema pela janela do editor grava o novo valor
  imediatamente.
- **`theme.ron`** — tema visual do editor no formato `ThemeTokens` (cores,
  raios, espaçamento e tipografia). Pode ser editado manualmente. Na primeira
  execução é criado com o tema embutido correspondente ao `theme_mode`; ao
  alternar o tema, é regravado com o tema embutido do novo modo.
- **`cache/session.json`** — cache da sessão de edição. Guarda todas as abas
  abertas (título, caminho do arquivo, conteúdo atual, texto salvo e título
  personalizado) e o índice da aba ativa, inclusive notas ainda não salvas. É
  gravado com debounce de 650 ms durante a edição e imediatamente ao fechar a
  janela. Ao reabrir o editor, todas as abas são recriadas na ordem salva, com
  a aba ativa restaurada. O formato antigo em
  `~/.config/rocket/editor/session.json` é migrado automaticamente para esse
  caminho na primeira execução.

### Terminal (`rde-terminal`)

O terminal usa `~/.config/rocket/rde-terminal/`:

- **`config.ron`** — preferências do terminal; guarda `schema_version` e
  `theme_mode`. É criado no primeiro boot herdando o modo de tema do shell e
  atualizado ao alternar o tema.
- **`theme.ron`** — tokens visuais do terminal (`ThemeTokens`), criados no
  primeiro boot e regravados ao alternar o tema.

### Gerenciador de arquivos (`rde-files`)

- **`~/.config/rocket/rde-files/config.ron`** — preferências de exibição do
  gerenciador de arquivos: `view_mode` (lista ou grade), `show_hidden`,
  `sort_key` e `sort_ascending`. O tema visual acompanha o tema global do shell
  em `~/.config/rocket/rde/theme.ron`.

### Shell (`rde`) e demais aplicativos

- **`~/.config/rocket/rde/`** — configuração do shell: `config.ron` (dock,
  barra superior, apps fixados, papel de parede, luz laranja, autoclick etc.),
  `theme.ron`, `capture.ron`, `greeter.ron` e, somente com consentimento,
  `clipboard_pins.ron`. Os detalhes de cada arquivo estão nas seções acima.
- **`rde-settings`** não possui configuração própria: ele edita
  `~/.config/rocket/rde/config.ron`, `theme.ron`, `greeter.ron` e os arquivos
  do sistema descritos em [Outras configurações do sistema](#outras-configurações-do-sistema).
- **`rde-greeter`** lê `~/.config/rocket/rde/greeter.ron` (ou
  `/etc/rde/greeter.ron` no boot) porque essa configuração é compartilhada
  entre o Settings e a tela de login; ele não grava estado próprio.
- **`rde-polkit-agent`** e **`rde-wallpaper`** não mantêm configuração
  persistente própria: usam o tema/config do shell e arquivos de runtime em
  `$XDG_RUNTIME_DIR/` (como os PIDs de instância única `rde-polkit-agent.pid`
  e `rde-wallpaper.pid`); o wallpaper também guarda originais em
  `~/.local/share/rocket/rde/wallpapers/originals/` e versões derivadas em
  `~/.cache/rocket/rde/wallpapers/`.
- **Caches do shell** que não são sessão de app ficam em
  `~/.cache/rocket/rde/` (catálogo de aplicativos, histórico da bateria,
  ícones de AppImage e papéis de parede derivados).

## Outras configurações do sistema

As páginas **Energia**, **Rede e Wi-Fi**, **Bluetooth**, **Aplicativos padrão**
e **Conta e usuário** de `rde-settings` não gravam em `config.ron`: elas
comandam os serviços e arquivos do sistema diretamente.

- **Aplicativos padrão** grava em `~/.config/mimeapps.list` (ou
  `$XDG_CONFIG_HOME/mimeapps.list`) na seção `[Default Applications]`,
  preservando as demais seções e associações. `Limpar` remove apenas as chaves
  do papel escolhido, voltando ao padrão global do sistema.
- **Conta e usuário** lê `getent passwd`/`id` e altera o nome completo com
  `chfn` e a senha com `chpasswd` (senha por entrada padrão, nunca na linha de
  comando). As duas operações usam `pkexec`, portanto precisam do agente
  Polkit do RDE em execução.
- **Rede e Wi-Fi**, **Bluetooth** e **Energia** não mantêm estado próprio:
  refletem o NetworkManager (`nmcli`), o BlueZ (`bluetoothctl`) e
  `powerprofilesctl`/`systemctl`/`loginctl`/backlight a cada carregamento.

## Tecla Windows/Super e Launchpad no Pila

O `install-rde` configura `~/.config/pila/config.toml` com:

```toml
launcher = "/caminho/instalado/rde toggle-launcher"
```

O `rde toggle-launcher` fala com o shell em execução pelo socket
`$XDG_RUNTIME_DIR/rde/shell.sock` (fallback `/tmp/rde-<uid>/shell.sock`). No
Pila, um toque limpo na tecla Windows/Super executa `launcher` e abre/fecha o
Launchpad; dois toques rápidos (dentro de 260 ms) cancelam o launcher e
alternam a visão geral de workspaces. O instalador preserva comentários e o
restante do `config.toml`, sobrescrevendo apenas a chave `launcher` de nível
raiz (e usando o lar do `SUDO_USER` quando roda via `sudo`). Com
`--no-desktop`, o `config.toml` do Pila não é alterado.

## Animação de camadas no Pila (opcional)

O shell anima os próprios painéis: abertura do Launchpad, menus, Control
Center, dock (hover, reordenação e auto-hide). O Pila também tem animações para
**superfícies de camada** (launchers, menus e notificações) — um fade/escala
curto ao mapear e um snapshot em fade ao destruir.

As superfícies do RocketDesktop são persistentes (fechar um painel só desliga
input/teclado), então normalmente não há conflito. Ainda assim, **é possível**
desligar a animação do Pila especificamente para o shell, deixando a animação
inteira por conta do RocketDesktop:

```toml
# ~/.config/pila/config.toml
[[layer-rule]]
namespace = "rde-*"       # rde-launcher, rde-overlay, rde-dock
animations = false
```

- `namespace` aceita curingas (`*`); os namespaces usados pelo shell são
  `rde-launcher`, `rde-overlay` e `rde-dock`.
- Em `[[layer-rule]]`, `animations` é um booleano: `false` desliga tanto a
  entrada quanto a saída animada da camada. Os painéis continuam abrindo com
  as transições do próprio shell.
- Para desligar globalmente (todas as superfícies de camada do compositor,
  incluindo notificações e barras de outros apps), use no `config.toml`:

  ```toml
  [animations]
  layer = false
  ```

- A granularidade por tipo (`animations = { open = false, close = false,
  minimize = false, maximize = false }`) existe apenas em `[[window-rule]]`;
  em `[[layer-rule]]` a chave é ligada/desligada.

Depois de salvar o `config.toml`, o Pila recarrega as regras automaticamente.
