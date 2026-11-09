# Relay

App desktop em Rust para rodar **N contas do Claude Code ao mesmo tempo**, uma por
`CLAUDE_CONFIG_DIR`. O app **não reimplementa o agente**: ele inicia o `claude.exe` oficial em
modo headless (`--input-format stream-json --output-format stream-json`) e desenha a interface
por cima. Por isso o comportamento é o mesmo do CLI e as conversas continuam aparecendo no
`claude --resume` do terminal.

| Parte | Pasta | O que é |
|---|---|---|
| Núcleo | `crates/relay-core` | config, contas, projetos, sessões, motor (`engine/`), métricas, migração |
| CLI | `crates/relay-cli` | binário `relay` (`accounts`, `migrate`, `limits`, `usage`, ...) |
| App | `src-tauri` | Tauri 2: comandos, watcher, render de markdown/diff |
| Interface | `ui` | React 19 + Vite + TypeScript + Tailwind 4 + Framer Motion + lucide-react (pnpm) |
| Interface antiga | `ui-leptos` | Leptos 0.7, **fora do build**: fica só como referência durante o port do chat e do painel |

A configuração do app fica em `%APPDATA%\Relay\config.toml` (contas, regras pasta → conta,
overrides e o caminho do `claude.exe`). A variável `RELAY_HOME` troca essa pasta, o que é
útil para testar sem mexer na configuração real.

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
cargo run -p relay-app # só o app; em debug ele carrega a interface do Vite acima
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
| `nsis\Relay_0.1.0_x64-setup.exe` | NSIS | **por usuário** (`perMachine: false`), sem UAC |
| `msi\Relay_0.1.0_x64_pt-BR.msi` | WiX v3 | por máquina (pede administrador) |

**Use o NSIS.** O MSI está nos alvos porque foi pedido, mas o template WiX do Tauri fixa
`InstallScope="perMachine"`: não dá para fazer um MSI por usuário sem substituir o template
(`bundle.windows.wix.template`). Quem quiser só o NSIS pode rodar
`cargo tauri build --bundles nsis`.

O que o `tauri.conf.json` define hoje (não dá para comentar dentro de JSON, então fica aqui):

| Chave | Valor | Por quê |
|---|---|---|
| `productName` | `Relay` | nome do `.exe`, do atalho e do que aparece nas notificações |
| `identifier` | `com.relay.desktop` | vira o **AppUserModelID** dos atalhos (veja abaixo) |
| `version` | `0.1.0` | versão do instalador e do "Programas e Recursos" |
| `bundle.publisher` | `Relay` | sem isso o Tauri usaria `relay` (2º pedaço do identifier) |
| `bundle.category` | `DeveloperTool` | metadado do pacote |
| `bundle.copyright` / `license` | `Copyright © 2026 Relay` / `MIT` | metadados do instalador |
| `bundle.shortDescription` / `longDescription` | texto em pt-BR | descrição no instalador e no painel |
| `bundle.targets` | `["nsis", "msi"]` | os dois instaladores do Windows |
| `windows.nsis.installMode` | `currentUser` | instala em `%LOCALAPPDATA%\Relay`, **sem UAC** |
| `windows.nsis.languages` | `["PortugueseBR", "English"]` | instalador em pt-BR (o Tauri traz `PortugueseBR.nsh`) |
| `windows.nsis.displayLanguageSelector` | `false` | usa o idioma do Windows; em pt-BR cai no 1º da lista |
| `windows.nsis.installerIcon` / `uninstallerIcon` | `icons/icon.ico` | ícone do instalador e do desinstalador |
| `windows.nsis.compression` | `lzma` | instalador menor |
| `windows.wix.language` | `["pt-BR"]` | MSI em pt-BR |
| `windows.wix.upgradeCode` | `ca9ce8f6-…` | fixo, senão cada mudança de nome cria um app "novo" |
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

- Menu Iniciar: `%AppData%\Microsoft\Windows\Start Menu\Programs\Relay.lnk`
- Área de trabalho: `%UserProfile%\Desktop\Relay.lnk`

Os dois recebem a propriedade `System.AppUserModel.ID = com.relay.desktop`. Não definimos
`startMenuFolder` de propósito: o atalho fica direto em *Programas*, que é onde o Windows procura
o AppUserModelID mais rápido.

### Nome nas notificações do Windows

As notificações mostram o nome do app **só quando existe um atalho no Menu Iniciar com o mesmo
AppUserModelID** que o app usa ao criar o toast. O `tauri-plugin-notification` só chama
`notification.app_id(identifier)` quando o executável **não** está em `target\debug` nem em
`target\release` — ou seja:

- rodando por `cargo tauri dev` / `cargo tauri build`, o toast sai como **"Windows PowerShell"**
  (é o AppUserModelID de fallback da API de toast). Isso é esperado e não é um defeito;
- rodando o app **instalado**, o toast sai como **"Relay"**.

Para conferir depois de instalar:

```powershell
# 1) o atalho existe e carrega o AppUserModelID certo?
$sh = New-Object -ComObject Shell.Application
$f = $sh.NameSpace("$env:APPDATA\Microsoft\Windows\Start Menu\Programs")
$f.ParseName("Relay.lnk").ExtendedProperty("System.AppUserModel.ID")   # -> com.relay.desktop

# 2) o Windows registrou o app para notificações?
Get-ChildItem "HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings" |
  Where-Object { $_.PSChildName -like "*relay*" }
```

Verificado em 09/11/2026 **sem instalar**, rodando o `.exe` de release copiado para fora de
`target\` e criando à mão um atalho de Menu Iniciar com o mesmo AppUserModelID (é o que a macro
`SetLnkAppUserModelId` do instalador faz). Depois do primeiro toast a chave
`HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\com.relay.desktop` passou
a existir, e **nenhuma** chave de `WindowsPowerShell` foi criada: o toast saiu com o
AppUserModelID do app, não com o de fallback. Nesta máquina o banner não chega a aparecer na
tela porque o shell do desktop foi substituído por um tema de terceiros que não desenha a
Central de Notificações do Windows — isso é do ambiente, não do app.

O `cargo tauri build` avisa que o identifier termina em `.app` e que isso "conflita com a
extensão de bundle do macOS". **No Windows o aviso é inofensivo** e foi mantido de propósito: o
identifier é exatamente o AppUserModelID gravado nos atalhos, e mudá-lo trocaria a identidade do
app para o Windows (notificações, dados do WebView2 em `%APPDATA%\com.relay.desktop`).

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
faixa vermelha no topo (`ui/src/setup.rs`) com três caminhos:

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
relay accounts                     # contas, login e limites
relay limits                       # 5h, semanal e créditos, com projeção e origem do dado
relay usage --since 7d             # tokens por conta/projeto/modelo
relay usage --since 7d --by-session # conversa por conversa, com dono e custo oficial
relay index --full                 # reindexa tudo do zero
relay diagnose                     # confere a contagem contra o `cost-state` do CLI
relay plan --kind seven_day --project <pasta>   # quanto da semana esse projeto consumiu
relay where <pasta>                # qual conta é dona de uma pasta
relay migrate --to trabalho --match 'C:\Users\Dev\Desktop\Trabalho'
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
