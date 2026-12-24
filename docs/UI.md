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
| `header_bar` / `HeaderBarProps` | barra de título CSD dos apps (ícone + título, slot de conteúdo, controles estilo Pila) |
| `workspace_pill` | botão numerado de workspace |
| `divider` / `divider_sized` | separador vertical |
| `app_tile` | tile de app da dock (hover, running, tooltip, right-click) |
| `app_icon_resolved` | ícone já resolvido (SVG/PNG/fallback) |
| `metric` | rótulo + valor + barra de progresso |

Estilos de superfície em `rde-ui::style`:

- `top_bar`, `dock`, `popover`, `card`;
- `app_icon_tile`, `running_dot_style`;
- `text_input`, `text_input_status`, `search_input`, `search_box`.

Métricas dos campos de entrada (centralizadas em `rde-ui::style` para que
Settings, Arquivos, Shell, Editor, Terminal, Polkit e Greeter fiquem iguais):

- `CONTROL_HEIGHT` — 28 px de altura fixa para todos os campos de texto e
  botões de ação (`text_button`), garantindo alinhamento em formulários,
  diálogos e barras de ferramentas;
- `INPUT_TEXT_SIZE` — 13,5 px para valor e placeholder de todos os campos;
- `INPUT_LINE_HEIGHT` — altura absoluta da linha do `TextInput` para que o
  campo meça exatamente `CONTROL_HEIGHT` (o iced não expõe `.height()`);
- `INPUT_PADDING` — padding horizontal padrão de formulários;
- `INPUT_PADDING_COMPACT` — padding horizontal de barras de ferramentas e
  diálogos;
- `SEARCH_BAR_HEIGHT` — igual a `CONTROL_HEIGHT` para barras de busca com
  ícone (headerbar e Arquivos);
- `text_input_status` aplica a borda accent de foco, e `search_input` +
  `search_box` desenham a busca como um único retângulo (ícone + texto + ×).

Scrollbars são padronizadas por `style::thin_scrollbar()` +
`style::scrollbar(theme)`: 4 px de largura, trilho transparente e polegar
arredondado com baixa opacidade (realça só no hover/arrasto). Todos os
`scrollable` (Settings, Files, Terminal, popups e sidebar) usam esse padrão.

## CSD dos apps (`components/header_bar.rs`)

Os apps com janela própria (`rde-settings`, `rde-files`, `rde-tasks`,
`rde-editor`, `rde-terminal`) rodam com `decorations: false` e desenham a própria barra de
título com `header_bar`:

- esquerda: `icon_badge` + título do app;
- centro: `HeaderBarProps::content` (busca nas Configurações; toolbar/breadcrumbs
  no Arquivos; no Tarefas, breadcrumb da aba + pausar/atualizar; subtítulo + ações no Editor e no Terminal);
- direita: botões minimizar/maximizar/fechar no estilo do Pila — bolinhas
  amarela/verde/vermelha (cinza sem foco, glifo escuro no hover), com
  `window::minimize`, `window::toggle_maximize` e `window::close`;
- o restante da barra usa `mouse_area` + `window::drag` (`xdg_toplevel::move`).
  Em compositores tiling (Pila com regra de tiling, Hyprland, niri, Sway) o
  arrasto pode ser ignorado; o fallback é o compositor gerenciar a janela.

O `iced` 0.14 não emite evento de maximizar: o botão só alterna o estado no
compositor e o app mantém `window::Id` via `window::oldest()`/`resize_events` e
o foco via `window::Event::Focused`/`Unfocused`.

## Headerbar (`apps/rde-shell/src/ui/top_bar.rs`)

- esquerda: marca (menu de energia) + nome do app em foco (apenas texto
  informativo, sem clique/menu) + menus tradicionais (Arquivo, Editar, Exibir,
  Ajuda);
- centro: relógio;
- direita: rede, volume, bateria, histórico de clipboard (opcional) e Control
  Center.

O nome acompanha a janela focada, reconciliada a partir de `pila msg windows`
(`focused`), sem abrir menu ao clicar. Os menus tradicionais (em
`ui/menu_bar.rs`) trazem Arquivo (nova/fechar janela, preferências, sair),
Editar (itens desabilitados, pois não há integração com o app focado), Exibir
(Launchpad, Control Center, recarregar config) e Ajuda.

Clicar no ícone de **bateria** abre um popup próprio (não o Control Center) com
carga, gráfico/detalhes e o seletor de **perfil de energia** (Economia,
Equilibrado, Desempenho) via `power-profiles-daemon`; o perfil ativo fica
destacado e erros/“Aplicando…” aparecem no próprio popup.

Quando `clipboard.show_history` está ativo, um ícone de **clipboard** aparece
ao lado dos indicadores. O popup lista até 10 textos copiados mantidos só na
memória do shell; clicar copia novamente, a lixeira remove e o alfinete fixa o
item. Fixar/salvar em disco só aparece com `allow_pinned_storage` habilitado e
o aviso de segurança aceito em **Configurações → Clipboard**; nesse caso apenas
os itens fixados vão para `~/.config/rocket/rde/clipboard_pins.ron` (`0600`).

O nome do app ocupa apenas a largura do texto (medida com as métricas da fonte
do tema), então não há espaço vazio entre ele e o primeiro menu. A posição do
popup é calculada a partir dessa mesma geometria, então ele abre sob o rótulo
clicado e os itens ficam alinhados. Com um menu aberto, passar o ponteiro por
outro rótulo troca para aquele menu. Sair da barra ou do popup agenda o
fechamento (~240 ms, com cancelamento se o ponteiro voltar). Em **layer-shell**
a barra é uma superfície pequena: os status abrem o Control Center e os menus
da barra usam a superfície de overlay (com a região de input limitada ao popup
para os rótulos continuarem hoveráveis).

## Dock (`apps/rde-shell/src/ui/dock.rs`)

- fixados vêm de `config.ron`, na ordem configurada;
- apps em execução entram no fim;
- hover levanta o ícone; o launcher no fim tem o mesmo comportamento;
- ponto indica app em execução e fica maior no app focado;
- clique abre/foca;
- botão direito abre o menu de contexto do app (`ui/dock_menu.rs`): abrir nova
  instância, fixar/remover da dock e fechar todas as janelas do app;
- arrastar um item reordena os fixados (apps em execução sem fixo são fixados
  na posição de destino); arrastar da grade do Launchpad para a dock fixa o app
  na posição de inserção mais próxima (um anel de accent mostra o slot; soltar
  no botão do lançador insere no início). Soltar em qualquer ponto da pílula —
  inclusive vãos e padding — funciona; o item arrastado sobe e cresce levemente
  enquanto está “na mão”;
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

## AutoClick (`apps/rde-shell/src/ui/autoclick.rs`)

- Em **Configurações → Barra superior**, a opção **AutoClick** controla
  `autoclick.show_button` em `config.ron`; quando ligada, o ícone aparece ao
  lado dos indicadores da headerbar e pulsa/enquanto ativo.
- O popup abre um cartão na superfície de overlay com a região de input
  limitada a ele, então o restante da tela continua clicável e o ponteiro
  virtual consegue atingir o alvo com o painel aberto.
- Dois modos em abas:
  - **Cliques**: clique contínuo no ponteiro atual, com intervalo, jitter,
    botão (esquerdo/direito/meio), 1–3 cliques por ciclo, limite total e
    contagem regressiva inicial de 2 s para o usuário posicionar o ponteiro;
  - **Script**: editor de texto mono com validação e resumo em tempo real
    (número de cliques, comandos e duração estimada), botão de exemplo quando
    vazio e botões para **capturar posição** ou **capturar clique** em um
    overlay de tela cheia (clique esquerdo confirma, direito/Esc cancela).
    O texto é salvo automaticamente com debounce.
- Sintaxe do script (uma instrução por linha, comentários `#` ou `//`, aliases
  em português e inglês):
  - `move X Y` / `mover para X Y` — posiciona o ponteiro em pixels lógicos;
  - `click [left|right|middle] [N]` / `clicar` — sem botão usa o botão padrão
    do painel; `N` entre 1 e 20;
  - `wait 500ms|1.5s|1min|500` / `esperar` — espera (máximo 24 h);
  - `repeat N { ... }` / `repetir` — repete o bloco (até 8 níveis, 10.000
    repetições e 100.000 comandos expandidos).
- O worker executa em thread própria e cancela a qualquer momento; o status
  mostra passo atual, contador, conclusão do script, limite atingido ou erro.
  No modo script o overlay usa teclado `OnDemand` para o editor receber foco ao
  ser clicado; a captura usa `Exclusive` para o Esc. O mouse virtual depende de
  `/dev/uinput` (regra udev `60-rde-uinput.rules` instalada pelo
  `install-rde`) e cobre o monitor principal/focado; em `Pila` com múltiplos
  monitores o mapeamento absoluto usa o primeiro output.

## Launchpad (`apps/rde-shell/src/ui/launcher.rs`)

- busca com resultados cacheados em `launcher_results`;
- grade de 7 colunas paginada, com ordem persistida em `launchpad_order`;
- apps já presentes na dock (fixados ou em execução) não aparecem na grade;
- arrastar um app para a borda/vão de outro tile reordena a grade (ou a pasta
  aberta) e mostra uma barra de inserção; soltar no centro de outro app cria
  uma pasta e no centro de uma pasta adiciona o app a ela. A ordem é gravada em
  `config.ron` e respeitada ao reabrir o shell;
- a dock é desenhada no rodapé da mesma superfície, então continua visível e
  clicável, e o arrasto grade → dock funciona inclusive em layer-shell;
- durante o arrasto, um “fantasma” com o ícone do app acompanha o ponteiro
  (desenhado um pouco acima dele, para o anel de destino na dock continuar
  visível); o tile de origem fica tingido de accent e o alvo na dock é o slot
  mais próximo;
- o comando externo `rde toggle-launcher` (usado pelo Pila na tecla
  Windows/Super) alterna a mesma superfície via IPC local;
- ícones vêm do catálogo resolvido em background; até chegar, usa fallback
  estático sem I/O no `view`.

## `rde-files` — arrastar e soltar arquivos

Arrastar um item (ou a seleção múltipla) para cima de uma **pasta** na lista ou
grade, de um **local** na barra lateral, de um **volume montado** ou de um
**segmento do caminho** (breadcrumbs) move os arquivos para lá; segurar `Ctrl`
copia em vez de mover. Soltar na **Lixeira** usa a lixeira freedesktop. A pasta
ou local sob o ponteiro fica destacado, um cartão flutuante acompanha o
ponteiro com a contagem/ação e o rodapé mostra a instrução. O início do
arrasto vem do `Pressable::on_press_start` (os itens consumiam o clique antes
do `mouse_area` externo), e o alvo de drop é aceito mesmo antes do limite de
arrasto para não perder eventos de entrada. O arrasto usa o estado `FileDrag` +
eventos de ponteiro do iced e reaproveita a mesma fila de operações com
progresso do copiar/colar. Eventos `FileDropped` do backend (quando
disponível, ex.: X11) também copiam arquivos soltos de outros apps para a
pasta aberta. (No Wayland, o winit 0.30 ainda não expõe drag-and-drop nativo; o
arrasto dentro do `rde-files` não depende disso.)

### Seleção por retângulo (marquee)

Clicar e arrastar no fundo vazio da lista ou da grade desenha um retângulo
azul translúcido (`apps/rde-files/src/marquee.rs`, `MarqueeArea`) e seleciona
todos os itens visíveis que ele intersecta; `Ctrl`/`Shift` somam à seleção
atual. O app converte as coordenadas locais do viewport para as mesmas faixas
de linha/célula usadas pela virtualização (`list_row_band`/`grid_cell_rect`) e
soma o deslocamento de rolagem, então a seleção continua alinhada com o que
está visível. Depois basta arrastar qualquer item selecionado para mover/copiar
o conjunto inteiro.

## `rde-files` — atalhos de teclado

A janela recebe os atalhos via subscription global (`listen_with`), ignorando
teclas consumidas por campos de texto focados, com `Esc` sempre chegando para
fechar diálogos/menus/limpar filtro. Atalhos disponíveis: `Ctrl+C`/`Ctrl+X`/
`Ctrl+V` (copiar/recortar/colar), `Ctrl+A`/`Ctrl+Shift+A` (selecionar/limpar),
`F2` (renomear), `Delete` (lixeira), `Ctrl+Shift+N` (nova pasta), `Ctrl+L`
(caminho), `Ctrl+F` (busca no cabeçalho), `Ctrl+H` (ocultos), `F5`/`Ctrl+R` (atualizar),
`Ctrl+1`/`Ctrl+2` (lista/grade), `Ctrl+D` (dispositivos), `Enter` (abrir),
`Backspace`/`Alt+↑` (pasta acima), `Alt+←`/`Alt+→` (voltar/avançar),
`Home`/`End`/`PgUp`/`PgDn`, `Alt+Home` (início) e `F1`/`Ctrl+/` (diálogo
"Atalhos de teclado"). As mesmas combinações aparecem no menu de contexto, no
menu hambúrguer e nos `tooltip` dos botões.

## `rde-files` — fila de operações e progresso

Cópias e movimentos (ex.: enviar arquivos para um pendrive) rodam numa thread
própria (`apps/rde-files/src/ops.rs`), serializados numa fila. O rodapé
inferior é apenas informativo (contagem, seleção, status e progresso — sem
botões/controles): as ações ficam centralizadas no menu de contexto do botão
direito e no menu hambúrguer. Nele aparece uma barra de progresso com arquivo
atual, itens, bytes (`enviado / total`), percentual e quantidade de operações
na fila; a UI permanece navegável e é possível copiar/recortar outra seleção e
colar para adicionar mais envios à fila enquanto o anterior roda. Cópias usam
buffer de 1 MiB, preservam permissões de forma best-effort (FAT/exFAT/NTFS
podem recusar `chmod` sem abortar) e mensagens de erro distinguem espaço
insuficiente, somente leitura, nome longo etc. O recarregamento da pasta
causado pela operação é feito ao final de cada trabalho da fila.

## `rde-files` — discos virtuais (SSH/SFTP)

A sidebar tem a seção **DISCOS VIRTUAIS**, com um item por servidor salvo e a
ação **Adicionar disco virtual** (também presente na página **Dispositivos e
unidades**). O diálogo pede nome opcional, servidor, porta (padrão 22), usuário
e pasta remota opcional; a conexão usa SSH/SFTP e nunca salva a senha.
Chaves/`ssh-agent` conectam sem interação; se o servidor exigir senha (ou a
chave tiver senha), um diálogo de login seguro aparece e a senha é usada só
para montar o disco.

Clicar no disco virtual na sidebar conecta automaticamente (ou abre direto se
já estiver montado) e navega para o ponto de montagem; o item mostra ponto
verde quando conectado, acento enquanto conecta e ponto apagado quando
desconectado. Arrastar arquivos para o item montado envia-os ao servidor pela
mesma fila de operações. Na página de dispositivos cada cartão permite
**Montar** manualmente, **Abrir**, **Editar** (quando desconectado),
**Desmontar** e **Remover** (com confirmação; arquivos remotos não são
apagados). O estado é atualizado por leitura de `/proc/self/mounts`, sem
bloquear a UI. Depende de `sshfs`, OpenSSH e `fuse3`.

## `rde-files` — cabeçalho, busca, filtros e menu

A headerbar mantém o nome **Arquivos** e apenas os controles de navegação
(`<`, `>`, subir e recarregar). A lupa fica imediatamente antes da trilha de
caminho: ao clicar (ou `Ctrl+F`), a área do caminho vira um campo de busca que
ocupa todo o espaço restante; `Esc` limpa/exita da busca. O funil ao lado abre
um popover com filtros de **tipo** (pastas, arquivos, imagens, vídeos, áudio,
PDFs, documentos, compactados, código), **data de modificação** (hoje, 7/30
dias, antigos) e **tamanho** (`< 1 MB`, `1–100 MB`, `> 100 MB`), combináveis
com a busca textual e com o botão **Limpar filtros**. O menu hambúrguer (três
traços) reúne apenas **Visualização** (alternar lista/grade e mostrar/ocultar
ocultos), **Ordenar por** (nome/tamanho/modificado/tipo) e **Atalhos de
teclado**; as ações de arquivo vivem no menu de contexto. A barra fixa de
filtro abaixo da headerbar e a fileira de ordenação da grade foram removidas;
na lista, os títulos das colunas continuam ordenando. A sidebar não exibe mais
dicas de atalhos no rodapé.

## `rde-files` — miniaturas

Imagens, vídeos e PDFs mostram miniaturas 256 px geradas em background por um
pool de 1–3 workers (`apps/rde-files/src/thumbs.rs`). O app só enfileira os
itens da faixa visível (mesma geometria da virtualização de lista/grade); ao
rolar ou navegar, o conjunto desejado é substituído, tarefas pendentes fora do
viewport/época são descartadas e resultados antigos são ignorados. O cache é em
duas camadas: LRU de 512 entradas em memória e PNG persistente em
`~/.cache/rocket/rde-files/thumbnails`, cuja chave FNV-128 inclui caminho,
tamanho, mtime, tipo e versão (invalidação automática por metadados). Limites:
imagens até 64 MB (16k px/100 MP), PDFs até 256 MB, vídeos até 4 GB; comandos
externos têm timeout de 8–10 s e `ffmpeg` roda com 1 thread. Falhas (arquivo
corrompido, formato não suportado, ferramenta ausente ou grande demais) viram
cache negativo em memória e o item mantém o ícone vetorial do tipo. Imagens
usam `image` + `fast_image_resize`; vídeos usam `ffmpeg` (frame em ~1 s);
PDFs usam `pdftoppm` com fallback `gs`.

## `rde-files` — menu de contexto

Clique com o botão direito em um arquivo/pasta abre um menu posicionado no
ponteiro (limitado às bordas da janela) com as ações disponíveis: **Abrir**,
**Executar AppImage** / **Instalar no sistema**, **Extrair aqui**, **Copiar**,
**Recortar**, **Colar**, **Compactar…**, **Renomear…**, **Mover para a
lixeira** e **Nova pasta**. Com múltiplos itens selecionados o menu atua sobre
a seleção; clicar com o botão direito em área vazia abre as ações da pasta
(**Nova pasta**, **Colar**, **Atualizar**, ocultos, **Selecionar tudo** e
alternar lista/grade) e, havendo seleção, repete também **Copiar**,
**Recortar**, **Compactar…**, **Renomear…** e **Mover para a lixeira**. Ele
fecha com clique fora, botão direito fora, `Esc` ou ao executar qualquer ação.
O widget `RightClickArea` (em `rde-ui`) entrega a posição do ponteiro sem
interferir no clique esquerdo/scroll.

## Configurações → Acessibilidade (modo luz laranja)

- A seção **Acessibilidade** (grupo Sistema) reúne o **Modo luz laranja**,
  filtro de luz azul aplicado no gamma dos monitores via `wlr-gamma-control`
  do Pila, com **Intensidade** de 0% (6500 K, quase neutra) a 100% (2000 K,
  mais laranja).
- **Sincronizar com o relógio** ativa a programação horária: dois campos
  `HH:MM` (início e término) com botão **Aplicar horários**. A validação aceita
  horas `00`–`23` e minutos `00`–`59`, normaliza para duas casas e informa o
  comportamento resultante (mesmo dia, travessia da meia-noite ou janela de
  24 h quando início = término). Erros aparecem em vermelho e não alteram os
  horários salvos.
- O cartão **Estado atual** mostra se o filtro está desligado, ativo o tempo
  todo, ativo agora ou fora do horário programado (atualizado pelo relógio
  local a cada minuto enquanto a página está aberta).
- O shell lê o relógio do sistema no tick de minuto (ou segundo, se os
  segundos da barra estiverem visíveis), reavalia a janela e envia a
  temperatura efetiva ao worker persistente. Fechar o Settings não remove o
  filtro; desligar o modo ou sair da janela restaura o gamma linear. Em
  sessões aninhadas/sem suporte ao protocolo, o compositor pode recusar a
  rampa e a tela permanece sem filtro.

## Tela de login (`rde-greeter`)

- Tela cheia com relógio, grade de usuários e campo de senha; `Esc` cancela a
  autenticação/seleção (ou fecha o preview fora do greetd).
- Cada usuário aparece só com avatar e nome (nomes longos truncados com `…`);
  no hover, um anel branco contorna o avatar com margem e o nome destaca.
  Avatares personalizados ficam em `/etc/rde/avatars/<usuario>.png` e podem
  ser definidos/removidos em **Settings → Conta e usuário**.
- Sem `GREETD_SOCK` válido (ex.: preview aberto pelo Settings), mostra um aviso
  e desabilita a autenticação, com botão **Fechar (Esc)** e janela fechável.
- **Energia** no canto inferior direito abre um popup **para cima** com
  Desligar/Reiniciar/Suspender/Hibernar somente para ações que o logind ou o
  fallback do sistema declarar suportadas; erros de execução aparecem no
  próprio popup.

Veja [`docs/GREETER.md`](GREETER.md) para o fluxo completo (Settings e boot
real) e os testes.

## Layer-shell

`rde --layershell` monta:

- barra superior: superfície inicial do `daemon`;
- dock: `NewLayerShell` ancorada embaixo;
- launcher: superfície própria ancorada abaixo da barra (a barra continua
  visível; a dock é desenhada dentro dela);
- Control Center, menus da barra/menu de contexto da dock e diálogos:
  superfície overlay persistente, reaproveitada entre aberturas.

As superfícies da dock, do Launchpad e do overlay são **persistentes**: fechar
um painel só limpa o conteúdo e desliga input/teclado (`SetInputRegion` +
`KeyboardInteractivityChange`). Isso evita que o compositor anime a superfície
de novo ou guarde um snapshot de "fantasma" ao fechá-la. Todas usam zona
exclusiva `DontCare` para não serem deslocadas duas vezes pela área reservada
da barra.

O modo preview continua sendo o padrão para desenvolvimento.
