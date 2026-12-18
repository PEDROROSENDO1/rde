# UI — Design system e superfícies

## Camadas

```text
rde-core   (sem iced)  tokens, config atômica, catálogo .desktop
   │
rde-ui     (iced)      tema shadcn, fontes, ícones, estilos, componentes
   │
rde-shell  (iced)      headerbar, dock, launcher, control center
apps       (iced)      rde-settings, rde-files (consomem rde-ui/rde-core)
```

Regra prática:

- **dado/configuração** → `rde-core`;
- **aparência/componente reutilizável** → `rde-ui`;
- **posicionamento e mensagens da superfície** → `rde-shell`;
- **estado/efeitos de um app** → `apps/rde-*` (ex.: `rde-files/src/app.rs`).

## Tema

`rde-core::ThemeTokens` é a fonte única de cores, raios, espaçamentos e fonte.
`rde-ui::RdeTheme` converte esses tokens para a paleta do `iced-shadcn`.

Arquivos:

- `~/.config/rocket/rde/theme.ron` — tema; se editado, tem precedência sobre `theme_mode`;
- `~/.config/rocket/rde/config.ron` — dock, headerbar, apps fixados e modo do tema.

A escrita usa `write_atomic` (temporário + `fsync` + `rename`).
Campos de config/tema que não tinham efeito foram removidos na limpeza do
design system.

## Componentes de `rde-ui::components`

| Componente | Uso |
|---|---|
| `text` / `strong` | texto com fonte e cor do tema |
| `panel` | superfície de popover com sombra e borda |
| `subtle_card` | cartão interno de popover/Control Center |
| `scrim` | fundo escuro de diálogo/overlay |
| `icon_badge` | badge quadrado com ícone |
| `text_button` | botão compacto `Primary`/`Ghost`/`Danger` |
| `wide_action_button` | botão largo com ícone + rótulo |
| `progress_bar` | barra de progresso fina |
| `bar_pill` | pílula de texto da headerbar (menus) |
| `status_pill` | ícone + rótulo (bateria, rede, ações) |
| `icon_pill` | botão de ícone com tooltip opcional |
| `icon_button` | botão de ícone quadrado com tooltip, estado ativo e desabilitado (apps) |
| `pressable` / `Pressable` | superfície clicável com hover/press interpolados |
| `workspace_pill` | botão numerado de workspace |
| `divider` / `divider_sized` | separador vertical |
| `app_tile` | tile de app da dock (hover, running, tooltip, right-click) |
| `app_icon_resolved` | ícone já resolvido (SVG/PNG/fallback) |
| `metric` | rótulo + valor + barra de progresso |

Estilos de superfície em `rde-ui::style`:

- `top_bar`, `dock`, `popover`, `card`;
- `app_icon_tile`, `running_dot_style`;
- `text_input`.

## Headerbar (`apps/rde-shell/src/ui/top_bar.rs`)

- esquerda: marca (menu de energia) + nome do app em foco (menu do app) +
  menus tradicionais (Arquivo, Editar, Exibir, Ajuda);
- centro: relógio;
- direita: rede, volume, bateria e Control Center.

O nome acompanha a janela focada, reconciliada a partir de `pila msg windows`
(`focused`). O menu do nome combina as ações de `[Desktop Action …]` do próprio
`.desktop` com ações reais de janela (minimizar/fechar), além de fixar na dock e
abrir uma nova janela. Os menus tradicionais (em `ui/menu_bar.rs`) trazem
Arquivo (nova/fechar janela, preferências, sair), Editar (itens desabilitados,
pois não há integração com o app focado), Exibir (Launchpad, Control Center,
recarregar config) e Ajuda.

O nome e os rótulos têm largura fixa; a posição do popup é calculada a partir
dessa geometria, então ele abre exatamente sob o rótulo clicado e os itens ficam
alinhados. Com um menu aberto, passar o ponteiro por outro rótulo troca para
aquele menu. Sair da barra ou do popup agenda o fechamento (~240 ms, com
cancelamento se o ponteiro voltar). Em **layer-shell** a barra é uma superfície
pequena: os status abrem o Control Center e os menus da barra/menu do app usam a
superfície de overlay (com a região de input limitada ao popup para os rótulos
continuarem hoveráveis).

## Dock (`apps/rde-shell/src/ui/dock.rs`)

- fixados vêm de `config.ron`, na ordem configurada;
- apps em execução entram no fim;
- hover levanta o ícone; o launcher no fim tem o mesmo comportamento;
- ponto indica app em execução e fica maior no app focado;
- clique abre/foca;
- botão direito abre o menu de contexto do app (`ui/dock_menu.rs`): abrir nova
  instância, fixar/remover da dock e fechar todas as janelas do app;
- arrastar um item reordena os fixados; arrastar da grade do Launchpad para a
  dock fixa o app na posição de inserção mais próxima (um anel de accent mostra
  o slot). Soltar em qualquer ponto da pílula — inclusive vãos e padding —
  funciona; o item arrastado sobe e cresce levemente enquanto está “na mão”;
- soltar fora da pílula cancela;
- **auto-hide**: em layer-shell a dock some quando alguma janela visível do
  workspace atual cobre a área dela no monitor. Ao encostar o ponteiro na faixa
  inferior (8 px) ela sobe de volta (tween de ~220 ms). A região de input passa
  para a superfície inteira imediatamente ao entrar, então mover o ponteiro para
  clicar não faz a dock “escapar”; ao sair há um atraso de ~260 ms antes de
  esconder, evitando piscar na borda. Enquanto um menu da dock está aberto ou há
  um arrasto em andamento ela permanece visível. Escondida, só esses 8 px
  recebem eventos (`SetInputRegion`), então cliques em janelas atrás da dock
  continuam funcionando;
- tooltips são desativados no modo layer-shell para não serem cortados.

## Launchpad (`apps/rde-shell/src/ui/launcher.rs`)

- busca com resultados cacheados em `launcher_results`;
- grade de 7 colunas paginada;
- apps já presentes na dock (fixados ou em execução) não aparecem na grade;
- a dock é desenhada no rodapé da mesma superfície, então continua visível e
  clicável, e o arrasto grade → dock funciona inclusive em layer-shell;
- durante o arrasto, um “fantasma” com o ícone do app acompanha o ponteiro
  (desenhado um pouco acima dele, para o anel de destino na dock continuar
  visível); o tile de origem fica tingido de accent e o alvo na dock é o slot
  mais próximo;
- ícones vêm do catálogo resolvido em background; até chegar, usa fallback
  estático sem I/O no `view`.

## `rde-files` — fila de operações e progresso

Cópias e movimentos (ex.: enviar arquivos para um pendrive) rodam numa thread
própria (`apps/rde-files/src/ops.rs`), serializados numa fila. O rodapé mostra
uma barra de progresso com arquivo atual, itens, bytes (`enviado / total`),
percentual e quantidade de operações na fila; a UI permanece navegável e é
possível copiar/recortar outra seleção e colar para adicionar mais envios à
fila enquanto o anterior roda. Cópias usam buffer de 1 MiB, preservam
permissões de forma best-effort (FAT/exFAT/NTFS podem recusar `chmod` sem
abortar) e mensagens de erro distinguem espaço insuficiente, somente leitura,
nome longo etc. O recarregamento da pasta causado pela operação é feito ao
final de cada trabalho da fila.

## `rde-files` — menu de contexto

Clique com o botão direito em um arquivo/pasta abre um menu posicionado no
ponteiro (limitado às bordas da janela) com as ações disponíveis: **Abrir**,
**Executar AppImage** / **Instalar no sistema**, **Extrair aqui**, **Copiar**,
**Recortar**, **Colar**, **Compactar…**, **Renomear…**, **Mover para a
lixeira** e **Nova pasta**. Com múltiplos itens selecionados o menu atua sobre
a seleção; clicar com o botão direito em área vazia abre as ações da pasta
(**Nova pasta**, **Colar**, **Atualizar**, ocultos, **Selecionar tudo** e
alternar lista/grade). Ele fecha com clique fora, botão direito fora, `Esc` ou
ao executar qualquer ação. O widget `RightClickArea` (em `rde-ui`) entrega a
posição do ponteiro sem interferir no clique esquerdo/scroll.

## Layer-shell

`rde --layershell` monta:

- barra superior: superfície inicial do `daemon`;
- dock: `NewLayerShell` ancorada embaixo;
- launcher: superfície própria ancorada abaixo da barra (a barra continua
  visível; a dock é desenhada dentro dela);
- Control Center, menus da barra/menu do app/menu de contexto da dock e
  diálogos: superfície overlay persistente, reaproveitada entre aberturas.

As superfícies da dock, do Launchpad e do overlay são **persistentes**: fechar
um painel só limpa o conteúdo e desliga input/teclado (`SetInputRegion` +
`KeyboardInteractivityChange`). Isso evita que o compositor anime a superfície
de novo ou guarde um snapshot de "fantasma" ao fechá-la. Todas usam zona
exclusiva `DontCare` para não serem deslocadas duas vezes pela área reservada
da barra.

O modo preview continua sendo o padrão para desenvolvimento.
