# Tandem

App desktop em Rust para rodar **N contas do Claude Code ao mesmo tempo**, uma por
`CLAUDE_CONFIG_DIR`. O app **não reimplementa o agente**: ele inicia o `claude.exe` oficial em
modo headless (`--input-format stream-json --output-format stream-json`) e desenha a interface
por cima. Por isso o comportamento é o mesmo do CLI e as conversas continuam aparecendo no
`claude --resume` do terminal.

| Parte | Pasta | O que é |
|---|---|---|
| Núcleo | `crates/tandem-core` | config, contas, projetos, sessões, motor (`engine/`), métricas, migração |
| CLI | `crates/tandem-cli` | binário `tandem` (`accounts`, `migrate`, `limits`, `usage`, ...) |
| App | `src-tauri` | Tauri 2: comandos, watcher, render de markdown/diff |
| Interface | `ui` | React 19 + Vite + TypeScript + Tailwind 4 + Framer Motion + lucide-react (pnpm) |

O que o app tem além do chat:

- **Contas e consumo**: uma conta por pasta de configuração, regras pasta → conta, limites de 5 h
  e semanais por conta, teto de consumo que para as conversas, e plano emprestado entre contas.
- **Controle de código**: painel de git com vários repositórios, grupos organizados por arrastar,
  grafo, worktrees, editor de `.env` e execução dos scripts do `package.json`.
- **Terminal integrado**: PowerShell, cmd, Git Bash ou WSL num pseudoterminal, no painel de baixo.
- **Controle remoto**: abre a conversa no Claude Code interativo com `--remote-control`, para
  continuar pelo claude.ai ou pelo celular.
- **Abas e janelas**: abas reordenáveis por arrastar; soltar uma aba fora da faixa abre outra janela.
- **Arquivos da sessão**: lista as pastas onde o Claude Code deixa o que gera (scratchpad, imagens,
  saídas em segundo plano) e abre cada arquivo num visualizador próprio: markdown, HTML, docx,
  planilhas, SQLite, imagens, CSV e código. O visualizador só lê e nunca executa.
- **Temas**: 32 temas, vários com cenário animado, e três níveis de efeitos.

A configuração do app fica em `%APPDATA%\Tandem\config.toml` (contas, regras pasta → conta,
overrides e o caminho do `claude.exe`). A variável `TANDEM_HOME` troca essa pasta, o que é
útil para testar sem mexer na configuração real.

O app já se chamou **ClaudeDuo** e **Relay**. Na primeira execução o Tandem herda os dados do
nome anterior: a pasta `%APPDATA%\Relay` é copiada (a original fica intacta), e as preferências
da interface (abas lembradas, grupos do git, larguras) vêm do `localStorage` do Relay. O Relay
instalado continua na máquina até ser desinstalado; os dois não se atualizam um ao outro.

---

## Requisitos

- **Windows 11** (o WebView2 já vem instalado; veja [WebView2](#webview2) para o instalador).
- **Rust** estável.
- **Node 20+** e **pnpm** (a interface é React/Vite):
  ```powershell
  npm install -g pnpm
  pnpm --dir ui install
  ```
- **Tauri CLI**:
  ```powershell
  cargo install tauri-cli --locked
  ```
- **Claude Code** instalado (`claude.exe`). O app procura no `PATH` e em `~\.local\bin`; se não
  achar, a faixa de primeira execução deixa você escolher o arquivo (veja abaixo).

## Desenvolvimento

```powershell
cargo tauri dev        # sobe o `pnpm dev` (Vite, porta 1420) e o app com recarga
cargo test --workspace # testes do núcleo, do CLI e dos comandos
pnpm --dir ui build    # tsc --noEmit + vite build (a verificação da interface)
```

Dá para rodar as duas metades separadas, que é o que ajuda a depurar:

```powershell
pnpm --dir ui dev      # só a interface, em http://localhost:1420 (os comandos Tauri falham)
cargo run -p tandem-app # só o app; em debug ele carrega a interface do Vite acima
```

Os testes marcados `#[ignore]` falam com o `claude.exe` de verdade e **gastam plano**. Rode só
quando quiser validar o protocolo:

```powershell
cargo test --workspace -- --ignored
```

## Build e instalador

```powershell
cargo tauri build --no-bundle   # só compila o .exe (validação rápida, não gera instalador)
cargo tauri build               # gera o NSIS (.exe) e o MSI
```

Saída (em `target/release/bundle/`):

| Arquivo | Alvo | Escopo |
|---|---|---|
| `nsis\Tandem_0.1.0_x64-setup.exe` | NSIS | **por usuário** (`perMachine: false`), sem UAC |
| `msi\Tandem_0.1.0_x64_pt-BR.msi` | WiX v3 | por máquina (pede administrador) |

**Use o NSIS.** O MSI está nos alvos porque foi pedido, mas o template WiX do Tauri fixa
`InstallScope="perMachine"`: não dá para fazer um MSI por usuário sem substituir o template
(`bundle.windows.wix.template`). Quem quiser só o NSIS pode rodar
`cargo tauri build --bundles nsis`.

O que o `tauri.conf.json` define hoje (não dá para comentar dentro de JSON, então fica aqui):

| Chave | Valor | Por quê |
|---|---|---|
| `productName` | `Tandem` | nome do `.exe`, do atalho e do que aparece nas notificações |
| `identifier` | `com.tandem.desktop` | vira o **AppUserModelID** dos atalhos (veja abaixo) |
| `version` | `0.1.0` | versão do instalador e do "Programas e Recursos" |
| `bundle.publisher` | `Tandem` | sem isso o Tauri usaria `tandem` (2º pedaço do identifier) |
| `bundle.category` | `DeveloperTool` | metadado do pacote |
| `bundle.copyright` / `license` | `Copyright © 2026 Tandem` / `MIT` | metadados do instalador |
| `bundle.shortDescription` / `longDescription` | texto em pt-BR | descrição no instalador e no painel |
| `bundle.targets` | `["nsis", "msi"]` | os dois instaladores do Windows |
| `windows.nsis.installMode` | `currentUser` | instala em `%LOCALAPPDATA%\Tandem`, **sem UAC** |
| `windows.nsis.languages` | `["PortugueseBR", "English"]` | instalador em pt-BR (o Tauri traz `PortugueseBR.nsh`) |
| `windows.nsis.displayLanguageSelector` | `false` | usa o idioma do Windows; em pt-BR cai no 1º da lista |
| `windows.nsis.installerIcon` / `uninstallerIcon` | `icons/icon.ico` | ícone do instalador e do desinstalador |
| `windows.nsis.compression` | `lzma` | instalador menor |
| `windows.wix.language` | `["pt-BR"]` | MSI em pt-BR |
| `windows.wix.upgradeCode` | `025822f3-…` | fixo dentro de um mesmo nome de app; trocou de propósito quando o Relay virou Tandem, para o MSI novo não se passar por atualização do antigo |
| `windows.allowDowngrades` | `false` | não deixa instalar uma versão mais velha por cima |
| `windows.webviewInstallMode` | `downloadBootstrapper` | veja [WebView2](#webview2) |

### Janela sem moldura e vidro (Mica)

A janela abre com `decorations: false` e `transparent: true`: a moldura do Windows não é
desenhada e o **DWM** pinta o material por trás da interface. Quem cuida disso é
`src-tauri/src/commands/window.rs`:

| O que | Como |
|---|---|
| Material de fundo | **Mica** (`DWMWA_SYSTEMBACKDROP_TYPE`), com **Acrylic** como alternativa; se nenhum existir, `"none"` e a interface pinta fundo sólido |
| Cantos arredondados | `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND` (sem isso, janela sem moldura tem canto quadrado) |
| Borda e sombra | `DWMWA_USE_IMMERSIVE_DARK_MODE` + `DWMWA_BORDER_COLOR`, reaplicados quando o tema troca de claro para escuro |
| Barra de título, botões e alças | desenhados pela interface (`ui/src/shell/`), usando `data-tauri-drag-region` e a API de janela do Tauri |

As permissões de janela que isso exige estão em `src-tauri/capabilities/default.json`
(`core:window:allow-start-dragging`, `allow-start-resize-dragging`, `allow-minimize`,
`allow-toggle-maximize`, `allow-close`, ...). Sem elas a barra de título não funciona.

O tema e o nível de efeitos ficam em `config.toml`, na seção `[ui]` — e não só no
`localStorage` — porque o backend precisa saber se o tema é claro ou escuro **antes** de a
interface carregar, para a janela não piscar na cor errada no primeiro quadro.

### Atalhos

O template NSIS do Tauri cria, **sempre** (fora dos modos `/UPDATE` e `/NS`):

- Menu Iniciar: `%AppData%\Microsoft\Windows\Start Menu\Programs\Tandem.lnk`
- Área de trabalho: `%UserProfile%\Desktop\Tandem.lnk`

Os dois recebem a propriedade `System.AppUserModel.ID = com.tandem.desktop`. Não definimos
`startMenuFolder` de propósito: o atalho fica direto em *Programas*, que é onde o Windows procura
o AppUserModelID mais rápido.

### Nome nas notificações do Windows

As notificações mostram o nome do app **só quando existe um atalho no Menu Iniciar com o mesmo
AppUserModelID** que o app usa ao criar o toast. O `tauri-plugin-notification` só chama
`notification.app_id(identifier)` quando o executável **não** está em `target\debug` nem em
`target\release` — ou seja:

- rodando por `cargo tauri dev` / `cargo tauri build`, o toast sai como **"Windows PowerShell"**
  (é o AppUserModelID de fallback da API de toast). Isso é esperado e não é um defeito;
- rodando o app **instalado**, o toast sai como **"Tandem"**.

Para conferir depois de instalar:

```powershell
# 1) o atalho existe e carrega o AppUserModelID certo?
$sh = New-Object -ComObject Shell.Application
$f = $sh.NameSpace("$env:APPDATA\Microsoft\Windows\Start Menu\Programs")
$f.ParseName("Tandem.lnk").ExtendedProperty("System.AppUserModel.ID")   # -> com.tandem.desktop

# 2) o Windows registrou o app para notificações?
Get-ChildItem "HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings" |
  Where-Object { $_.PSChildName -like "*tandem*" }
```

Verificado em 09/11/2026 **sem instalar**, rodando o `.exe` de release copiado para fora de
`target\` e criando à mão um atalho de Menu Iniciar com o mesmo AppUserModelID (é o que a macro
`SetLnkAppUserModelId` do instalador faz). Depois do primeiro toast a chave
`HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\com.tandem.desktop` passou
a existir, e **nenhuma** chave de `WindowsPowerShell` foi criada: o toast saiu com o
AppUserModelID do app, não com o de fallback. Nesta máquina o banner não chega a aparecer na
tela porque o shell do desktop foi substituído por um tema de terceiros que não desenha a
Central de Notificações do Windows — isso é do ambiente, não do app.

O `cargo tauri build` avisa que o identifier termina em `.app` e que isso "conflita com a
extensão de bundle do macOS". **No Windows o aviso é inofensivo** e foi mantido de propósito: o
identifier é exatamente o AppUserModelID gravado nos atalhos, e mudá-lo trocaria a identidade do
app para o Windows (notificações, dados do WebView2 em `%APPDATA%\com.tandem.desktop`).

O item 2 só aparece **depois do primeiro toast**. Se o nome continuar errado, o cache de atalhos
do shell costuma ser a causa: `Stop-Process -Name explorer` (o Explorer reinicia sozinho) e
mande um toast de novo.

### WebView2

`webviewInstallMode` está em `downloadBootstrapper` (o padrão do Tauri) com `silent: true`:

- **Windows 11 e Windows 10 atualizado:** o WebView2 já vem instalado e **nada é baixado**;
- **máquina sem WebView2:** o instalador baixa o *bootstrapper* da Microsoft (~1,5 MB) e o roda
  em silêncio.

As outras opções foram descartadas: `offlineInstaller` engordaria o instalador em ~127 MB e
`fixedRuntime` em ~180 MB, sem ganho nesta máquina. `skip` deixaria o app abrir uma janela em
branco em quem não tivesse o runtime.

### Ícones

`src-tauri/icons/icon.ico` tem 6 tamanhos (16, 24, 32, 48, 64 e 256 px, PNG de 32 bits), que é o
que o instalador, a barra de tarefas e o Explorer precisam. Para regerar tudo a partir do SVG:

```powershell
cargo tauri icon src-tauri/icons/app-icon.svg
```

---

## Primeira execução

Quando o `claude.exe` não é encontrado, `get_config` devolve `claude_exe_error` e a UI mostra uma
faixa vermelha no topo (`ui/src/shell/SetupBanner.tsx`) com três caminhos:

1. **Procurar claude.exe…** abre o seletor nativo (plugin `tauri-plugin-dialog`);
2. **colar o caminho** no campo e confirmar com *Usar* ou `Enter`;
3. **Detectar de novo**, que repete a busca no `PATH` e em `~\.local\bin`.

Em qualquer um deles o backend (`src-tauri/src/commands/setup.rs`) roda `<exe> --version` antes
de gravar: a saída precisa conter "Claude Code", senão o caminho é recusado com a mensagem de
erro. Só então o caminho vai para `claude_path` no `config.toml` — e se a detecção automática já
acharia o mesmo executável, o campo fica vazio, para uma atualização do CLI não quebrar nada.

Quando **nenhuma conta tem credencial**, aparece uma faixa discreta com atalho para a tela
*Contas*, onde fica o botão "Conectar conta" (abre o `claude` num terminal com o
`CLAUDE_CONFIG_DIR` da conta para o `/login`).

## Linha de comando

```powershell
tandem accounts                     # contas, login e limites
tandem limits                       # 5h, semanal e créditos, com projeção e origem do dado
tandem usage --since 7d             # tokens por conta/projeto/modelo
tandem usage --since 7d --by-session # conversa por conversa, com dono e custo oficial
tandem index --full                 # reindexa tudo do zero
tandem diagnose                     # confere a contagem contra o `cost-state` do CLI
tandem plan --kind seven_day --project <pasta>   # quanto da semana esse projeto consumiu
tandem where <pasta>                # qual conta é dona de uma pasta
tandem migrate --to trabalho --match 'C:\Users\Dev\Desktop\Trabalho'
```

### Como o uso é contado

De quem é cada chamada sai **da própria transcrição**, não da pasta:

| Fonte na transcrição | O que diz | `via` |
|---|---|---|
| `session-owner` | a conta que rodou a conversa | `owner` |
| `attachment` / `credential_org` | a organização trocou no meio da conversa | `org` |
| nada (histórico antigo) | sobra a regra de pasta — **uso estimado** | `folder` |

Consequências: a mesma conversa copiada em duas pastas de conta conta **uma** vez (a chave é
a conversa, não a pasta), e mudar uma regra de pasta não reescreve o passado de quem tem dono
declarado. Mudar a lógica de atribuição sobe o `INDEX_VERSION` em `store.rs`, e o banco
reindexa sozinho na abertura seguinte.

O número principal é **tokens novos** (entrada + saída + escrita de cache). Leitura de cache
aparece em separado: em 7 dias de uso real ela deu 1,5 bilhão contra 38 milhões de tokens
novos, então somar os dois dá um número grande que não quer dizer nada.
