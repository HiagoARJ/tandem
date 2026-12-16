# Arquitetura do Tandem

Este documento explica como as peças se encaixam e por que foram desenhadas assim. Para
compilar e usar, veja o [README](../README.md); para o instalador, [instalador.md](instalador.md).

> [!NOTE]
> A interface é a de `ui/` (React). A primeira, em Leptos, foi removida quando o porte
> terminou; comentários como "Porte de `ui-leptos/...`" no código registram de onde cada
> peça veio.

## Visão geral

```mermaid
graph LR
    subgraph app["tandem-app (src-tauri)"]
        UI["interface React<br/>(WebView2)"]
        CMD["commands do Tauri"]
    end
    subgraph core["tandem-core"]
        ENG["engine<br/>(um processo por aba)"]
        MET["metrics<br/>(índice e limites)"]
    end
    CLI[("claude.exe<br/>oficial")]
    PROJ[("conversas (.jsonl)<br/>em projects/ de cada conta")]
    DB[("state.db<br/>config.toml")]
    OS["Windows<br/>(git, shells, notificações)"]

    UI -- "invoke" --> CMD
    CMD -- "eventos (chat-event, ...)" --> UI
    CMD --> ENG
    ENG -- "stream-json (stdin/stdout)" --> CLI
    CLI -- "grava" --> PROJ
    CMD -- "lê" --> PROJ
    MET -- "indexa" --> PROJ
    MET -- "grava" --> DB
    CMD -- "git, pseudoterminal, toasts" --> OS
```

O workspace tem três pacotes Rust e a interface:

| Pacote | Depende de | Responsabilidade |
|---|---|---|
| `tandem-core` | `tokio`, `rusqlite`, `serde` | contas, regras pasta → conta, sessões, motor do CLI, métricas, migração de histórico |
| `tandem-cli` | core, `clap` | binário `tandem`: contas, limites, consumo, migração |
| `tandem-app` (`src-tauri`) | core, `tauri`, `portable-pty`, `syntect`, `calamine` | o app: comandos para a interface, janelas, terminal, git, visualizador |
| `ui` | React 19, zustand, xterm.js | a interface; não é crate Rust |

O `tandem-core` não conhece o Tauri. Por isso a linha de comando e o app usam exatamente
a mesma lógica de contas e de consumo, e os testes do núcleo rodam sem janela.

## A decisão central: o agente é o CLI oficial

O Tandem **não reimplementa o Claude Code**. Cada aba de conversa é um processo
`claude.exe` iniciado em modo headless:

```
claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages [--resume <sessão>]
```

com o `CLAUDE_CONFIG_DIR` da conta dona da pasta. O app escreve mensagens e respostas de
permissão no `stdin` e lê eventos do `stdout`.

Por que assim:

- **Comportamento idêntico ao do terminal.** Ferramentas, permissões, sub-agentes, skills,
  MCP e compactação são os do CLI; uma versão nova do Claude Code chega ao app sem
  nenhuma mudança aqui.
- **As conversas são do CLI.** Quem grava os `.jsonl` em `<conta>\projects\` é o
  `claude.exe`. O Tandem **nunca escreve nessas pastas**: só lê. Uma conversa iniciada no
  app continua no `claude --resume` do terminal, e o contrário também.
- **O custo:** o app depende do que o modo headless oferece. O Remote Control, por
  exemplo, só existe na sessão interativa; por isso o botão de controle remoto abre a
  conversa num terminal, em vez de ligá-lo na própria aba.

### O motor (`tandem-core/src/engine`)

- **`protocol.rs`**: os tipos das linhas de entrada e de saída do `stream-json`.
- **`process.rs`**: inicia o processo, lê e escreve de forma assíncrona e expõe o
  `EngineHandle` (enviar mensagem, interromper, trocar modelo e modo, encerrar).
- **`permissions.rs`**: as decisões de permissão (permitir, negar, "sempre", perguntas do
  `AskUserQuestion`, aprovação de plano).

Os testes do motor não gastam plano: o binário `tandem-fake-claude` reproduz gravações
reais do protocolo (`tests/fixtures/live_*.jsonl`).

## Contas

Uma conta é uma **pasta de configuração** do Claude Code. A conta padrão usa `~/.claude`
sem definir variável nenhuma (definir `CLAUDE_CONFIG_DIR` mudaria onde o CLI guarda o
`.claude.json` e o nome da credencial); as outras recebem `CLAUDE_CONFIG_DIR`.

De qual conta é uma pasta de projeto sai, nesta ordem, de: um override daquela pasta, a
regra de prefixo mais específica, a conta padrão (`Config::account_for`).

**Plano emprestado.** Uma conversa pode consumir o plano de outra conta sem sair da pasta
da dona: o processo sobe com `CLAUDE_CODE_OAUTH_TOKEN` igual ao *access token* da outra
conta. O *refresh token* nunca é usado: duas pastas renovando o mesmo token deslogariam
uma delas. Como o CLI não registra na transcrição qual credencial usou, o app guarda os
trechos emprestados em `borrowed_plans` e a indexação atribui o consumo a quem pagou.

## Consumo e limites

- **Índice** (`metrics/indexer.rs`): lê as transcrições de todas as contas e grava os
  eventos de uso no `state.db`. É reconstruível: mudar a lógica de atribuição sobe o
  `INDEX_VERSION` e o banco reindexa sozinho.
- **De quem é cada chamada** (`metrics/attribution.rs`): sai da própria transcrição (o
  dono declarado da sessão, a troca de organização no meio da conversa) e só cai na regra
  de pasta para histórico antigo.
- **Limites** (`metrics/limits.rs`): vêm do cache que o CLI grava na sessão interativa e,
  ao vivo, do evento `rate_limit_event` do próprio stream, convertido e persistido. No modo
  headless o CLI não grava esse cache, então os limites de uma conta usada só pelo app
  aparecem depois da primeira mensagem enviada.
- **Teto de consumo** (`commands/guard.rs`): uma thread própria reavalia os limites a cada
  5 segundos, interrompe as conversas que consomem o plano da conta que passou do teto e
  recusa mensagens novas. É uma thread, e não uma reação a evento, porque o bloqueio
  também precisa se desfazer sozinho quando a janela de tempo reinicia.

## O app (`src-tauri`)

Cada área tem um módulo em `commands/`, que declara os próprios comandos com a macro
`command_group!`; `commands/mod.rs` só junta os grupos.

| Módulo | O que faz |
|---|---|
| `chat.rs` (+ `chat/`) | processos de conversa, eventos do stream, diff das edições, mapa de sub-agentes |
| `sessions.rs`, `accounts.rs`, `setup.rs` | árvore de conversas, contas e login, primeira execução |
| `metrics.rs`, `guard.rs` | painel de consumo, alertas, notificações, teto por conta |
| `git.rs`, `runner.rs`, `envfiles.rs` | git (chama o `git` do `PATH`), scripts do `package.json`, editor de `.env` |
| `terminal.rs` | shells num pseudoterminal (ConPTY, via `portable-pty`) |
| `context.rs`, `viewer.rs` | pastas de contexto da sessão e visualizador de arquivos |
| `window.rs` | vidro da janela (Mica/Acrylic), janelas extras, encerramento por janela |

Fora de `commands/`: `transcript.rs` transforma as linhas do `.jsonl` em itens prontos
para exibir, `render.rs` converte markdown e código em HTML já realçado, e `watcher.rs`
observa as pastas `projects\` das contas.

### A interface recebe HTML pronto

Markdown, código com realce e diff são renderizados **no Rust** e chegam à interface como
HTML. A interface não tem parser de markdown nem tabela de cores de sintaxe: a mesma
função desenha a transcrição lida do disco, o texto que chega em streaming e o visualizador
de arquivos.

### Comandos e eventos

A interface chama **comandos** (`invoke`) e ouve **eventos**. Os principais:

| Evento | Quando |
|---|---|
| `chat-event` | cada passo de uma conversa viva (texto em streaming, ferramenta, permissão, resultado), com a chave da aba |
| `sessions-changed` | um `.jsonl` mudou no disco (inclusive por uma conversa no terminal) |
| `config-changed` | conta, regra ou override mudou |
| `limits-updated`, `metrics-updated`, `guard-changed` | consumo e bloqueios |
| `run-output` / `run-exit`, `term-output` / `term-exit` | scripts e terminais |

Uma conversa parada é lida do disco; uma conversa viva chega por `chat-event`. Quando o
turno termina, o que está na tela é o mesmo que o CLI gravou.

### Várias janelas

Arrastar uma aba para fora cria outra janela do mesmo processo. Conversas e terminais
guardam o rótulo da janela que os abriu: fechar uma janela encerra só os dela, e os
scripts em execução, que são do app inteiro, só param quando a última janela fecha
(`window::closed`). Os terminais mandam a saída apenas para a janela dona.

## A interface (`ui`)

| Pasta | Papel |
|---|---|
| `shell/` | barra de título com abas, barra lateral de conversas, barra de status, seletor e cenário de tema |
| `chat/` | transcrição, composer, permissões, sub-agentes, arquivos da sessão; **uma loja por aba** |
| `git/` | painel de controle de código, grafo, execução de scripts |
| `terminal/`, `viewer/` | terminal (xterm.js) e visualizador de arquivos |
| `dashboard/`, `pages/` | consumo, contas, tela inicial |
| `stores/`, `lib/` | estado global (zustand), ponte com o backend, tipos |

Decisões que valem saber antes de mexer:

- **Estado por aba.** Cada conversa tem a própria loja; trocar de aba esconde o painel em
  vez de desmontá-lo, para não perder rolagem nem texto em digitação.
- **A transcrição não é virtualizada.** A altura dos itens muda o tempo todo (streaming,
  cartões que expandem); a lista mostra os 200 itens mais recentes e carrega os anteriores
  sob demanda.
- **Temas são tokens de CSS.** Um tema redefine cores (e, nos temas da coleção, fonte,
  cantos e cenário); os componentes só leem tokens. Todo token de texto passa 4.5:1 no pior
  caso do vidro.
- **Sem `backdrop-filter` em item de lista.** O vidro fica nos contêineres; linha de lista
  usa cor translúcida comum, senão a rolagem trava.

## Segurança

- **Caminhos conferidos no backend.** Comandos que leem arquivo só aceitam caminhos dentro
  das pastas que lhes cabem: transcrições dentro de `projects\` de uma conta configurada;
  o visualizador, só as pastas de contexto da sessão; o editor de `.env`, só arquivos com
  nome de `.env` dentro do repositório.
- **O visualizador nunca executa.** HTML abre num `iframe` com `sandbox` vazio; SQLite abre
  só para leitura; script e executável não são abertos pelo programa padrão.
- **Shells e scripts vêm de listas fechadas.** O terminal só abre shells detectados na
  máquina (a interface escolhe por identificador, nunca por caminho), e o executor só roda
  scripts que existem no `package.json`.
- **Segredos não saem do lugar.** O conteúdo de um `.env` nunca vai para aviso, título de
  aba ou `localStorage`, e as credenciais das contas ficam onde o Claude Code as grava.

## Dados

| Onde | O quê | Quem escreve |
|---|---|---|
| `%APPDATA%\Tandem\config.toml` | contas, regras, overrides, tetos, tema | o app |
| `%APPDATA%\Tandem\state.db` | índice de consumo, limites medidos, planos emprestados | o app |
| `<conta>\projects\` | conversas | **só o `claude.exe`** |
| `%LOCALAPPDATA%\com.tandem.desktop` | preferências da interface (`localStorage`) | o WebView2 |

O `state.db` é um índice: apagá-lo perde o histórico de limites medidos, mas o consumo é
reindexado das transcrições.
