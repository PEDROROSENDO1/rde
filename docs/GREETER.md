# Tela de login (`rde-greeter`) — autenticação e menu de energia

## Fluxos

### Boot inicial do sistema (greetd)

1. O `greetd` executa `/opt/rde/bin/rde-greeter-session` como usuário `greeter`
   e exporta `GREETD_SOCK` apontando para o socket Unix criado para aquela
   sessão de login.
2. `extra/greetd/rde-greeter-session` exporta `GREETD_SOCK` explicitamente,
   sobe o `pila` com `/etc/greetd/rde-greeter.toml` e usa
   `--quit-with-command -c rde-greeter`. Assim o `pila` encerra com o mesmo
   status do greeter quando o login termina, permitindo ao `greetd` assumir o
   VT (o wrapper antigo executava `kill -TERM "$PPID"` com `$PPID` expandido
   pelo shell antes do `exec`, o que podia sinalizar o processo errado).
3. O greeter valida `GREETD_SOCK` no boot (existência e tipo socket Unix, sem
   abrir conexão de sondagem). Se válido, mostra os usuários e autentica via
   protocolo do `greetd` (create_session → auth_message → start_session).
4. Após `success`, o greeter encerra com código 0; o `pila` encerra; o `greetd`
   inicia a sessão `rde-session`.

Se `GREETD_SOCK` estiver ausente, inválido ou inacessível no boot, o greeter
não tenta autenticar: mostra um aviso explícito, desabilita o campo/Env e
mantém **Esc**, botão **Fechar (Esc)** e o menu de energia funcionando. Falhas
fatais de socket durante uma tentativa também desabilitam novas tentativas e
exibem o erro, sem prender o usuário.

### Settings → Tela de login → Pré-visualizar

O botão **Pré-visualizar** em `rde-settings` abre o `rde-greeter` como processo
filho com:

- `RDE_GREETER_CONFIG=<~/.config/rocket/rde/greeter.ron>`;
- `RDE_GREETER_PREVIEW=1`;
- `GREETD_SOCK` removido do ambiente (`env_remove`).

Nesse modo o greeter nunca chama o `greetd`, mesmo que houvesse um socket
herdado. A tela mostra a mensagem de pré-visualização, deixa a senha/Entrar
desabilitados e pode ser fechada com **Esc** ou **Fechar (Esc)** (a janela
também é `closeable`). O processo é iniciado com `spawn_detached`, evitando
zumbis no Settings.

### Autenticação sem deadlock

- `Esc` fecha primeiro o popup de energia, depois cancela uma autenticação em
  andamento (incrementando o id da requisição para ignorar respostas antigas) e
  volta à lista de usuários; em preview/fora do greetd encerra o greeter.
- `LoginFinished` só é aplicado se o id da requisição ainda for o atual.
- O erro de `GREETD_SOCK` foi separado em causas legíveis (variável ausente,
  caminho inexistente/inacessível, caminho que não é socket Unix).

## Avatares e grade de usuários

- A grade mostra apenas o avatar e o nome abaixo (sem cartão/fundo ao redor).
  Com o ponteiro sobre um usuário, um anel branco de 2 px aparece separado do
  avatar por um respiro de 5 px e o nome destaca a cor; nomes longos são
  truncados com `…`.
- Os usuários humanos vêm de `/etc/passwd` (mesmo filtro compartilhado por
  `rde-platform::users` entre greeter e Settings).
- Em **Settings → Conta e usuário → Ícones de perfil dos usuários**, escolha um
  usuário e o caminho de uma imagem (PNG, JPG, WebP, GIF ou BMP). A imagem é
  recortada em quadrado centralizado, redimensionada para 256×256 PNG e gravada
  em `/etc/rde/avatars/<usuario>.png` (diretório `755`, arquivo `644`) via
  `pkexec`. Assim o greeter, que roda como usuário `greeter`, consegue ler o
  arquivo. **Remover ícone** apaga o PNG e o greeter volta à inicial do nome.
- O caminho do diretório pode ser redirecionado em desenvolvimento com
  `RDE_AVATAR_DIR`.

## Menu de energia

O canto inferior direito do greeter tem o botão **Energia**. Ao clicar, abre
um popup **para cima**, ancorado no canto inferior direito, com as ações
suportadas pelo host:

- **Desligar** (`poweroff`);
- **Reiniciar** (`reboot`);
- **Suspender** (`suspend`);
- **Hibernar** (`hibernate`).

As capacidades vêm de `rde-platform::status::power_capabilities()`: consulta
`org.freedesktop.login1.Manager` via D-Bus (`CanPowerOff`, `CanReboot`,
`CanSuspend`, `CanHibernate`, com timeout curto), onde `yes`/`challenge`
habilitam e `no`/`na` ocultam a ação. Sem D-Bus/logind, há fallback para
`/sys/power/state` (`mem`/`freeze`/`disk`) e detecção do systemd para
desligar/reiniciar. O popup só exibe ações suportadas e mostra sucesso ou a
mensagem de erro real de `systemctl --no-block`/logind — nada de botão morto
ou falha silenciosa.

Para o menu funcionar no boot (usuário `greeter`, sem sessão gráfica comum), o
`install-rde` instala
`/etc/polkit-1/rules.d/49-rde-greeter.rules` autorizando apenas esse usuário
às ações de energia do logind.

## Testes e verificação manual

Automáticos:

```bash
cargo test -p rde-greeter -p rde-platform -p rde-settings -p install-rde
cargo clippy --workspace --all-targets -- -D warnings
```

Cobertura unitária inclui validação de `GREETD_SOCK` (ausente, vazio,
inexistente, arquivo comum e socket Unix), parsing do flag de preview, parsing
das respostas `Can*` do logind, suporte por ação, e o ambiente do comando de
preview do Settings (`RDE_GREETER_PREVIEW=1` e `GREETD_SOCK` removido).

Manual — Settings:

1. Abrir `rde-settings` → **Tela de login** → **Pré-visualizar**.
2. Confirmar o aviso de pré-visualização, campo/botão de login desabilitados
   e ausência do erro de `GREETD_SOCK`.
3. Pressionar **Esc** (ou clicar **Fechar (Esc)**) e confirmar que a janela
   fecha e o desktop continua utilizável, sem reboot.
4. Abrir o botão **Energia** no canto inferior direito e confirmar o popup
   abrindo para cima, listando só as ações suportadas pelo host.

Manual — boot real:

1. Instalar com `install-rde` (sistema) — `--install-deps` inclui o pacote
   `greetd` no Arch Linux — e reiniciar pelo `greetd`.
2. Entrar com a senha: o `rde-greeter` comunica com `GREETD_SOCK`, encerra, o
   `pila` encerra e a sessão `rde-session` inicia.
3. Testar senha errada (erro de autenticação mantém a tela, sem travar), `Esc`
   (volta à lista de usuários) e o menu de energia (desligar/reiniciar/
   suspender/hibernar conforme suporte do host).
