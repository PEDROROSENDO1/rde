# rde-terminal

Terminal com abas do RocketDesktop. Cada aba é uma sessão real em um
pseudo-terminal (PTY) executando o shell do usuário (`$SHELL`, com fallback
para `/bin/bash` e `/bin/sh`), com emulação VT baseada no `alacritty_terminal`
(crates `iced_term`, vendorizada em `vendor/iced_term` com correções locais).

Suporta cores 16/256/truecolor, cursor, tela alternativa (vim, htop, less),
histórico de rolagem (10.000 linhas), redimensionamento do PTY, seleção com
mouse, copiar/colar, links clicáveis com Ctrl+clique e título dinâmico via OSC.

## Executar

Precisa de uma sessão gráfica Wayland ou X11 (o app usa iced/wgpu):

```bash
cargo run -p rde-terminal
# ou
cargo run --bin rde-terminal
```

Para gerar o binário de release (é o que o `install-rde` instala em
`/opt/rde/bin/rde-terminal`):

```bash
cargo build --release -p rde-terminal
# instala o conjunto completo do RDE
cargo run --release -p install-rde -- --yes
```

Dentro do terminal, o shell é iniciado em `$HOME` com `TERM=xterm-256color`,
`COLORTERM=truecolor` e `TERM_PROGRAM=rde-terminal`. Se algo não abrir, rode
pelo terminal do sistema para ver o log em stderr:

```bash
RUST_LOG=rde_terminal=debug,iced_term=debug rde-terminal
```

## Dependências extras

- `iced_term` 0.8 (vendorizada em `vendor/iced_term`) e sua árvore:
  `alacritty_terminal`, `vte`, `rustix-openpty`, `signal-hook`, `open` e
  `tokio` (features usadas pelo widget).

Nenhum binário externo é necessário: o PTY é criado pelo kernel
(`openpty`/`fork`/`exec`) e o shell vem do sistema.

## Atalhos

| Atalho | Ação |
|---|---|
| `Ctrl+Shift+T` | Nova aba |
| `Ctrl+Shift+W` | Fecha a aba ativa (na última, fecha a janela) |
| `F2` | Renomeia a aba ativa |
| `Ctrl+Shift+C` | Copia a seleção |
| `Ctrl+Shift+V` | Cola |
| `Ctrl+Clique` | Abre link sob o cursor |
| `Esc` | Cancela o diálogo de renomear |
| `Ctrl+C`, `Ctrl+D`, `Ctrl+L`, `Ctrl+Z`, … | Enviados ao shell/programa como em qualquer terminal |
| `↑` / `↓` / `Tab` / `Enter` / `Backspace` / `F1`, `F3`–`F20` | Enviados ao shell/programa (`F2` é reservado para renomear a aba) |

O tema claro/escuro do app é aplicado à paleta do terminal e também pode ser
alternado pelo botão na barra superior.

## Persistência

Tema escuro/claro e configuração ficam em
`~/.config/rocket/rde-terminal/config.ron` e `theme.ron`.
