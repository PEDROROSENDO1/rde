# rde-terminal

Terminal com abas do RocketDesktop, construído com iced 0.14, `rde-ui` e um
filesystem virtual em memória compartilhado entre as sessões.

## Executar

```bash
cargo run -p rde-terminal
# ou
cargo run --bin rde-terminal
```

## Dependências extras

Nenhuma crate externa nova: o app usa `iced`, `rde-core`, `rde-ui`, `chrono`,
`mimalloc`, `tracing` e `tracing-subscriber`, todas já presentes no workspace.

## Atalhos

| Atalho | Ação |
|---|---|
| `Enter` | Executa o comando da aba ativa |
| `↑` / `↓` | Navega o histórico de comandos da aba ativa |
| `Ctrl+T` | Nova aba |
| `Ctrl+W` | Fecha a aba ativa (exceto se for a última) |
| `Ctrl+L` | Limpa a saída da aba ativa |
| `F2` | Renomeia a aba ativa |
| `Esc` | Cancela o diálogo de renomear |

## Comandos

`help`, `clear`, `echo <texto>`, `pwd`, `ls [caminho]`, `cd [dir]`,
`cat <arquivo>`, `mkdir <dir>`, `touch <arquivo>`, `date`, `whoami`, `exit`.

## Persistência

Tema escuro/claro e configuração ficam em
`~/.config/rocket/rde-terminal/config.ron` e `theme.ron`.
