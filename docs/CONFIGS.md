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
    wallpaper: (
        // Cópia do original em ~/.local/share/rocket/rde/wallpapers/originals
        source: Some("/home/usuario/.local/share/rocket/rde/wallpapers/originals/original.png"),
        fit: Fill,             // Fill, Fit, Stretch ou Center
        original_name: Some("foto.jpg"),
    ),
)
```

Campos ausentes usam o padrão e valores fora da faixa são normalizados ao
carregar/salvar.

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
