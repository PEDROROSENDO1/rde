# rde-editor

Editor de texto com abas do RocketDesktop, construído com iced 0.14,
`iced::widget::text_editor`, componentes de `rde-ui` e sessão persistente.

## Executar

```bash
cargo run -p rde-editor
# ou
cargo run --bin rde-editor
```

## Dependências extras

Nenhuma crate externa nova: o app usa `iced`, `rde-core`, `rde-ui`, `serde`,
`serde_json`, `mimalloc`, `tracing` e `tracing-subscriber`, todas já presentes
no workspace. Abrir e salvar usam um modal com caminho digitado (sem `rfd`).

## Atalhos

| Atalho | Ação |
|---|---|
| `Ctrl+N` | Nova aba |
| `Ctrl+S` | Salva a aba ativa (pede caminho se ainda não tiver arquivo) |
| `Ctrl+Shift+S` | Salvar como |
| `Ctrl+W` | Fecha a aba ativa (pede confirmação se houver alterações) |
| `Ctrl+F` | Abre/foca a barra de buscar e substituir |
| `Ctrl+Shift+T` | Reabre a última aba fechada |
| `F2` | Renomeia a aba ativa |
| `Esc` | Fecha diálogo modal ou a barra de busca |
| `Enter` na busca | Vai para a próxima ocorrência |

## Recursos

- Abas com estado isolado (`text_editor::Content` por documento), indicador
  `●` de alterações não salvas, renomear e fechar com confirmação.
- Sempre há pelo menos uma aba aberta; fechar a última cria um documento novo.
- Barra de status com linha/coluna, palavras, caracteres, estado de salvamento
  e caminho do arquivo ativo.
- Buscar/substituir com contagem de ocorrências, diferenciar maiúsculas e
  substituição individual ou total.
- Tema escuro/claro alternável e persistido em
  `~/.config/rocket/text-editor/config.ron` e `theme.ron`.
- Sessão salva em `~/.config/rocket/text-editor/cache/session.json` com
  debounce e flush ao fechar a janela (todas as abas abertas, inclusive as não
  salvas, são restauradas na próxima execução).
