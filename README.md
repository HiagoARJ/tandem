<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="112" alt="Emblema do Tandem">
</p>

<h1 align="center">Tandem</h1>

<p align="center">
  Várias contas do Claude Code ao mesmo tempo, num app desktop para Windows feito em Rust + Tauri.<br>
  Chat, git, terminal e consumo por conta, sobre o CLI oficial.
</p>

---

> [!CAUTION]
> **O Tandem é um projeto NÃO OFICIAL.** Não tem nenhuma relação com a Anthropic, que
> não o autoriza nem o apoia.
>
> Ele não substitui o Claude Code: precisa do **`claude` oficial instalado e de uma
> conta sua**, e cada mensagem consome o plano dessa conta. Usar várias contas e
> ferramentas de terceiros está sujeito aos
> [termos da Anthropic](https://www.anthropic.com/legal/consumer-terms); confira se o
> seu uso está de acordo. Você usa por sua conta e risco; veja a [licença](LICENSE)
> (sem garantia).

## O que é

O Tandem roda **N contas do Claude Code em paralelo**, cada uma com a própria pasta de
configuração (`CLAUDE_CONFIG_DIR`). Ele **não reimplementa o agente**: inicia o
`claude.exe` oficial em modo headless (`--input-format stream-json --output-format
stream-json`), um processo por aba, e desenha a interface por cima. Por isso o
comportamento é o mesmo do CLI, e as conversas continuam aparecendo no `claude --resume`
do terminal.

Cada pasta de projeto pertence a uma conta, por regras pasta → conta. O app mostra
quanto cada conta já gastou dos limites de 5 horas e da semana, e pode parar as conversas
quando um teto escolhido por você é atingido.

A janela é [Tauri 2](https://tauri.app) com a interface em React; todo o resto (contas,
motor do CLI, métricas, git, terminal) é Rust.

O alvo é o **Windows 10/11 x64**.

## Funcionalidades

- **Contas**: uma por pasta de configuração, com login próprio, cor e regras pasta → conta;
  uma conversa pode usar o plano de outra conta sem sair da pasta da dona.
- **Chat**: streaming, ferramentas, aprovações, modo plano, sub-agentes com mapa, imagens
  coladas, fila de mensagens e histórico compatível com o `claude --resume`.
- **Consumo**: limites de 5 h e semanais por conta, tokens por projeto, modelo e conversa,
  alertas e teto de consumo que interrompe as conversas.
- **Controle de código**: painel de git com vários repositórios, grupos organizados por
  arrastar, grafo, branches, worktrees, mensagem de commit pela IA e editor de `.env`.
- **Execução**: scripts do `package.json` e **terminal integrado** (PowerShell, cmd, Git
  Bash, WSL) no painel de baixo.
- **Controle remoto**: abre a conversa no Claude Code interativo com `--remote-control`,
  para continuar pelo claude.ai ou pelo celular.
- **Abas e janelas**: abas reordenáveis por arrastar; soltar uma aba fora da faixa abre
  outra janela.
- **Arquivos da sessão**: lista as pastas onde o Claude Code deixa o que gera (scratchpad,
  imagens, saídas em segundo plano) e abre cada arquivo num visualizador próprio:
  markdown, HTML, docx, planilhas, SQLite, imagens, CSV e código. O visualizador só lê e
  nunca executa.
- **Personalização**: 32 temas, vários com cenário animado, três níveis de efeitos e
  janela com Mica/Acrylic.
- **Notificações** do Windows: resposta pronta, aprovação pendente e alertas de limite.
- Também há uma **linha de comando** (`tandem`) para contas, limites, consumo e migração
  de histórico.

## Baixar

Os instaladores ficam em [Releases](https://github.com/HiagoARJ/tandem/releases/latest), e a
página do projeto em [hiagoarj.github.io/tandem](https://hiagoarj.github.io/tandem/).

| Sistema | Arquivo |
|---|---|
| Windows 10/11 (64 bits) | `Tandem_…_x64-setup.exe` (não pede administrador) ou `.msi` |
| Linux (64 bits) | `.deb` (Debian, Ubuntu), `.rpm` (Fedora) ou `.AppImage` |
| macOS | `…_aarch64.dmg` (Apple Silicon) ou `…_x64.dmg` (Intel) |

O app é desenvolvido e testado no Windows. As versões de Linux e macOS são compiladas pelo
GitHub Actions ([release.yml](.github/workflows/release.yml)) e ainda não foram testadas em
uso. Nenhum instalador é assinado: no macOS, abra pelo botão direito → "Abrir" na primeira
vez. Para publicar uma versão nova: `git tag v0.2.0 && git push origin v0.2.0`.

## Como compilar

### Requisitos (Windows)

1. **Rust** estável, toolchain MSVC:
   ```powershell
   winget install --id Rustlang.Rustup -e
   rustup default stable-x86_64-pc-windows-msvc
   ```
2. **Build Tools do Visual Studio** com "Desenvolvimento para desktop com C++":
   ```powershell
   winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   ```
3. **Node.js 20+** e **pnpm** para a interface:
   ```powershell
   winget install --id OpenJS.NodeJS.LTS -e
   npm install -g pnpm
   ```
4. **Tauri CLI**:
   ```powershell
   cargo install tauri-cli --locked
   ```
5. O **WebView2** já vem no Windows 11 (no Windows 10, instale pelo site da Microsoft).
6. O **Claude Code** instalado (`claude.exe`) e com login feito.

O SQLite é compilado junto; não precisa instalar mais nada.

### Compilar e rodar

```powershell
pnpm --dir ui install
cargo tauri dev        # sobe o Vite (porta 1420) e o app, com recarga
cargo tauri build      # gera os instaladores em target\release\bundle\
```

Para verificar:

```powershell
cargo test --workspace # testes do núcleo, do CLI e dos comandos
pnpm --dir ui build    # tsc --noEmit + vite build
```

Os testes marcados `#[ignore]` falam com o `claude.exe` de verdade e **gastam plano**;
rode só para validar o protocolo: `cargo test --workspace -- --ignored`.

Os binários **não são assinados**: o SmartScreen pode mostrar "O Windows protegeu o
computador" na primeira execução ("Mais informações" → "Executar assim mesmo").

O instalador, os atalhos, o nome nas notificações, o WebView2 e os ícones estão
explicados em [docs/instalador.md](docs/instalador.md).

## Primeira execução

Quando o `claude.exe` não é encontrado, aparece uma faixa vermelha no topo com três
caminhos:

1. **Procurar claude.exe…** abre o seletor de arquivo;
2. **colar o caminho** no campo e confirmar com *Usar* ou `Enter`;
3. **Detectar de novo**, que repete a busca no `PATH` e em `~\.local\bin`.

Em qualquer um deles o app roda `<exe> --version` antes de gravar: a saída precisa
conter "Claude Code", senão o caminho é recusado.

Quando **nenhuma conta tem credencial**, aparece uma faixa com atalho para a tela
*Contas*, onde fica o botão "Conectar conta" (abre o `claude` num terminal com a pasta
de configuração da conta, para o `/login`).

## Onde ficam os dados

Em **`%APPDATA%\Tandem`**. A variável `TANDEM_HOME` troca essa pasta, o que é útil para
testar sem mexer na configuração real.

| O quê | Onde |
|---|---|
| Contas, regras pasta → conta, tema e caminho do `claude.exe` | `config.toml` |
| Índice de consumo, limites medidos e planos emprestados | `state.db` (SQLite) |
| Abas lembradas, grupos do git e larguras dos painéis | `localStorage` do WebView2, em `%LOCALAPPDATA%\com.tandem.desktop` |
| Conversas | **não ficam aqui**: são do Claude Code, em `<pasta da conta>\projects\` |

O Tandem nunca escreve nas pastas `projects\` das contas; só o CLI escreve lá.

O app já se chamou **ClaudeDuo** e **Relay**. Na primeira execução o Tandem herda os
dados do nome anterior: a pasta `%APPDATA%\Relay` é copiada (a original fica intacta), e
as preferências da interface vêm do `localStorage` do Relay. O Relay instalado continua
na máquina até ser desinstalado; os dois não se atualizam um ao outro.

> [!IMPORTANT]
> As credenciais de cada conta ficam na pasta de configuração dela (`.credentials.json`),
> gravadas pelo Claude Code. **Quem copiar essa pasta usa a sua conta.** Não a
> compartilhe nem a sincronize em nuvem.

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

## Estrutura

| Pasta | Papel |
|---|---|
| [`src-tauri`](src-tauri) | App desktop (Tauri 2): comandos para a interface, janelas, terminal, git, visualizador, render de markdown e diff |
| [`ui`](ui) | Interface em React 19 + TypeScript (Vite, Tailwind 4, zustand, Framer Motion) |
| [`crates/tandem-core`](crates/tandem-core) | Núcleo: config, contas, projetos, sessões, motor do CLI (`engine/`), métricas e migração |
| [`crates/tandem-cli`](crates/tandem-cli) | Linha de comando `tandem` |
| [`docs`](docs) | Arquitetura e detalhes do build e do instalador |

A interface nunca fala com o `claude.exe` diretamente: chama **comandos** do backend, que
conversa com o processo do CLI e devolve **eventos** (`chat-event`, `term-output`,
`run-output`) com o que mudou. Mais detalhes em [docs/arquitetura.md](docs/arquitetura.md).
