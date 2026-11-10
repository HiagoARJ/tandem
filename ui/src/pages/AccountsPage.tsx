/**
 * Tela "Contas": adicionar, editar, remover, conta padrão, regras de pasta, overrides por
 * projeto, login ("Conectar conta"), status oficial e limites.
 *
 * Porte de `ui-leptos/src/accounts_page.rs`: mesmos campos, mesmas validações, mesmos textos.
 */

import { AnimatePresence, motion } from "motion/react";
import {
  CircleCheck,
  FolderOpen,
  Link,
  Pencil,
  Plus,
  RefreshCw,
  Star,
  Trash2,
  TriangleAlert,
  UserRoundPlus,
  Users,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState, type CSSProperties } from "react";
import { toast } from "sonner";
import { api, errMsg, events, listen } from "../lib/tauri";
import { ageMs, lines, resetIn } from "../lib/format";
import { hasLogin, identityLabel, type AccountView, type MigrateProgress } from "../lib/types";
import { money } from "../dashboard/fmt";
import { useEffectiveLimits } from "../dashboard/store";
import { fail, useApp } from "../stores/app";
import { Badge, Dot } from "../components/Badge";
import { Button, ButtonRow, IconButton } from "../components/Button";
import { CardHeader, ErrorBox, GlassCard, Notice, Page, Section, staggerCards } from "../components/Glass";
import { ColorInput, Field, Select, Switch, TextArea, TextInput } from "../components/controls";
import { LimitRow } from "../components/Meter";
import { ConfirmModal } from "../components/Modal";
import { viewVariants } from "../lib/motion";

/* =============================================================================================
   Formulário de conta nova
   ============================================================================================= */

/** Mesma regra do backend (`Config::validate`): letras, números, `-` e `_`. */
const ID_OK = /^[A-Za-z0-9_-]+$/;

function AddAccountForm({ onDone }: { onDone: () => void }) {
  const reloadAccounts = useApp((s) => s.reloadAccounts);
  const accounts = useApp((s) => s.accounts);
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  const [color, setColor] = useState("#10b981");
  const [dir, setDir] = useState("");
  const [prefixes, setPrefixes] = useState("");
  const [copyShared, setCopyShared] = useState(true);
  // Plugins precisam ser REINSTALADOS: `installed_plugins.json` guarda caminhos absolutos, então
  // copiar o arquivo não funcionaria. O backend registra o marketplace e roda `claude plugin
  // install` de cada plugin habilitado nas settings da conta padrão.
  const [installPlugins, setInstallPlugins] = useState(true);
  const [busy, setBusy] = useState(false);
  const [log, setLog] = useState<string[]>([]);
  const [step, setStep] = useState("");
  const [criada, setCriada] = useState<string | null>(null);
  // Erro em linha: o do campo id (validado aqui, antes de ir ao backend) e o que o backend
  // devolver. Antes os dois só apareciam num toast, que some e cobria o composer.
  const [tentou, setTentou] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  const idLimpo = id.trim();
  const erroId = !idLimpo
    ? "Informe um id (vira o nome da pasta: ~/.claude-<id>)."
    : !ID_OK.test(idLimpo)
      ? "Use só letras sem acento, números, - ou _ (sem espaço)."
      : accounts.some((a) => a.id === idLimpo)
        ? `Já existe uma conta com o id “${idLimpo}”.`
        : null;
  // O id vazio só vira erro depois da primeira tentativa; o resto aparece enquanto digita.
  const mostraErroId = idLimpo ? erroId : tentou ? erroId : null;

  // Andamento da criação DESTA conta (o backend emite com `job = "add:<id>"`).
  useEffect(() => {
    const p = listen<MigrateProgress>(events.MIGRATE_PROGRESS, (e) => {
      if (e.job === `add:${id.trim()}` && !e.done) setStep(e.label);
    });
    return () => void p.then((un) => un());
  }, [id]);

  const criar = async () => {
    const i = idLimpo;
    setTentou(true);
    setErro(null);
    if (erroId) return;
    setBusy(true);
    setLog([]);
    setStep("preparando a pasta…");
    try {
      const r = await api.addAccount({
        id: i,
        name: name.trim() || null,
        color,
        prefixes: lines(prefixes),
        dir: dir.trim() || null,
        copy_shared: copyShared,
        install_plugins: installPlugins,
      });
      toast.success(`Conta '${r.account.id}' criada em ${r.account.dir}.`);
      setLog(r.log);
      setCriada(r.account.name);
      void reloadAccounts();
    } catch (e) {
      setErro(errMsg(e));
    } finally {
      setStep("");
      setBusy(false);
    }
  };

  return (
    <GlassCard level={3} className="p-4" variants={viewVariants} initial="initial" animate="animate" exit="exit">
      <h3 className="mb-3 text-lg font-semibold text-fg">Nova conta</h3>
      <div className="mb-3 grid grid-cols-2 gap-3">
        <Field label="Id" hint="letras, números, - ou _ · vira a pasta ~/.claude-<id>" error={mostraErroId}>
          <TextInput
            autoFocus
            placeholder="ex.: cliente"
            value={id}
            aria-invalid={mostraErroId ? true : undefined}
            onChange={(e) => setId(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void criar();
            }}
          />
        </Field>
        <Field label="Nome">
          <TextInput placeholder="ex.: Cliente X" value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label="Cor">
          <ColorInput value={color} onChange={setColor} />
        </Field>
        <Field label="Pasta (opcional)">
          <TextInput placeholder={`~/.claude-${id.trim() || "<id>"}`} value={dir} onChange={(e) => setDir(e.target.value)} />
        </Field>
        <Field label="Pastas de projeto desta conta (uma por linha)" className="col-span-2">
          <TextArea rows={3} placeholder={"C:\\Users\\voce\\Desktop\\Cliente"} value={prefixes} onChange={(e) => setPrefixes(e.target.value)} />
        </Field>
        <div className="col-span-2 flex flex-col gap-2">
          <Switch
            checked={copyShared}
            onChange={setCopyShared}
            label="Copiar da conta padrão"
            description="settings, commands, skills, agents e CLAUDE.md (só o que faltar)"
          />
          <Switch
            checked={installPlugins}
            onChange={setInstallPlugins}
            label="Reinstalar os plugins habilitados"
            description="registra o marketplace e roda “claude plugin install”; pode demorar e usa a internet"
          />
        </div>
      </div>
      {erro && <ErrorBox className="mb-3">{`Não deu para criar a conta: ${erro}`}</ErrorBox>}
      <div className="flex flex-wrap items-center gap-3">
        <Button variant="primary" icon={UserRoundPlus} loading={busy} onClick={() => void criar()}>
          {busy ? "Criando…" : "Criar conta"}
        </Button>
        {step && <span className="text-sm text-muted">{step}</span>}
        {!criada && !busy && <span className="text-sm text-muted">Depois, use “Fazer login” no cartão dela.</span>}
      </div>
      {log.length > 0 && (
        <ul className="mt-3 max-h-56 overflow-y-auto rounded-sm bg-surface-2 p-2 pl-5 font-mono text-xs text-muted">
          {log.map((l, i) => (
            <li key={i} className="list-disc">
              {l}
            </li>
          ))}
        </ul>
      )}
      {criada && (
        <div className="mt-3 flex items-center gap-2">
          <Notice tone="ok" className="flex-1">{`Conta “${criada}” pronta. Falta o login: use “Fazer login” no cartão dela.`}</Notice>
          <Button variant="secondary" onClick={onDone}>
            Fechar
          </Button>
        </div>
      )}
    </GlassCard>
  );
}

/* =============================================================================================
   Edição
   ============================================================================================= */

function EditAccount({ account, onDone }: { account: AccountView; onDone: () => void }) {
  const [name, setName] = useState(account.name);
  const [color, setColor] = useState(account.color);
  const [model, setModel] = useState(account.default_model ?? "");
  const [prefixes, setPrefixes] = useState(account.rules.join("\n"));

  const salvar = async () => {
    try {
      await api.updateAccount({ id: account.id, name, color, default_model: model, prefixes: lines(prefixes) });
      toast.success("Conta atualizada.");
      onDone();
    } catch (e) {
      fail("Salvar conta", e);
    }
  };

  return (
    <motion.div
      initial={{ opacity: 0, height: 0 }}
      animate={{ opacity: 1, height: "auto" }}
      exit={{ opacity: 0, height: 0 }}
      className="overflow-hidden"
    >
      <div className="mt-3 rounded-md border border-line bg-surface-2 p-3">
        <div className="mb-3 grid grid-cols-2 gap-3">
          <Field label="Nome">
            <TextInput value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="Cor">
            <ColorInput value={color} onChange={setColor} />
          </Field>
          <Field label="Modelo padrão (vazio = o do CLI)" className="col-span-2">
            <TextInput placeholder="ex.: opus, sonnet" value={model} onChange={(e) => setModel(e.target.value)} />
          </Field>
          <Field label="Pastas de projeto desta conta (uma por linha; substitui as regras atuais)" className="col-span-2">
            <TextArea rows={3} value={prefixes} onChange={(e) => setPrefixes(e.target.value)} />
          </Field>
        </div>
        <div className="flex items-center gap-2">
          <Button variant="primary" onClick={() => void salvar()}>
            Salvar
          </Button>
          <Button variant="subtle" onClick={onDone}>
            Cancelar
          </Button>
        </div>
      </div>
    </motion.div>
  );
}

/* =============================================================================================
   Cartão de conta
   ============================================================================================= */

function AccountCard({ account: a, index }: { account: AccountView; index: number }) {
  const [editing, setEditing] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [statusJson, setStatusJson] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const reloadAccounts = useApp((s) => s.reloadAccounts);

  const chamar = async (o: "login" | "status" | "default" | "remove" | "reveal") => {
    try {
      if (o === "login") {
        await api.loginAccount(a.id);
        toast.info("Login aberto numa janela do terminal. Conclua no navegador.");
        void reloadAccounts();
      } else if (o === "status") {
        setBusy(true);
        setStatusJson(JSON.stringify(await api.authStatus(a.id), null, 2));
      } else if (o === "default") {
        await api.setDefaultAccount(a.id);
      } else if (o === "remove") {
        await api.removeAccount(a.id);
        toast.success(`Conta '${a.id}' removida do app. A pasta foi mantida.`);
      } else {
        await api.revealPath(a.dir);
      }
    } catch (e) {
      fail("Conta", e);
    } finally {
      setBusy(false);
      setConfirmRemove(false);
    }
  };

  // Mesma fonte da barra de status e da tela inicial (módulo de métricas, com o cache do CLI de reserva).
  const efetivos = useEffectiveLimits(a.id, a.limits);
  const logado = hasLogin(a);
  const limites = (() => {
    const l = efetivos;
    if (!l)
      return (
        <p className="text-sm text-muted">
          {logado ? "Limite ainda não medido: aparece depois da primeira resposta numa conversa desta conta." : "Sem login, sem limite: faça o login primeiro."}
        </p>
      );
    if (l.other_identity) return <p className="text-sm text-muted">O cache de limites é de outra conta. Abra uma conversa nesta conta para atualizar.</p>;
    return (
      <div className="flex flex-col gap-1.5">
        {l.windows.map((w) => (
          <LimitRow key={w.kind} label={w.label} percent={w.percent} warn={!!w.severity && w.severity !== "normal"} hint={resetIn(w.resets_at)} />
        ))}
        {l.extra && (
          <LimitRow
            label="Créditos extras"
            percent={l.extra.percent}
            hint={`${money(l.extra.used, l.extra.currency)} de ${money(l.extra.limit, l.extra.currency)} · ${
              l.extra.enabled
                ? "ativado"
                : l.extra.disabled_reason === "out_of_credits"
                  ? "desativado (sem créditos)"
                  : l.extra.disabled_reason
                    ? `desativado (${l.extra.disabled_reason})`
                    : "desativado"
            }`}
          />
        )}
        {l.breakdown.length > 0 && (
          <div className="text-xs text-muted">{`Semana por superfície: ${l.breakdown.map(([n, p]) => `${n} ${Math.round(p)}%`).join(" · ")}`}</div>
        )}
        <div className="text-xs text-muted">{`atualizado ${ageMs(l.fetched_ms)}`}</div>
      </div>
    );
  })();

  return (
    <GlassCard
      level={2}
      lustre
      accent={a.color}
      className="p-4"
      layout
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ delay: staggerCards(index) }}
      style={{ "--acc": a.color } as CSSProperties}
    >
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <Dot color={a.color} size={11} />
        <h3 className="text-lg font-semibold text-fg">{a.name}</h3>
        <code className="font-mono text-xs text-muted select-text">{a.id}</code>
        {a.is_default && (
          <Badge tone="acc" icon={Star}>
            padrão
          </Badge>
        )}
        {!a.dir_exists && (
          <Badge tone="warn" icon={TriangleAlert}>
            pasta não existe
          </Badge>
        )}
        {a.dir_exists && !logado && (
          <Badge tone="warn" icon={TriangleAlert}>
            sem login
          </Badge>
        )}
        {a.login_in_progress && <Badge tone="info">login em andamento</Badge>}
      </div>

      <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)]">
        <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-3.5 gap-y-1.5 text-sm">
          <dt className="text-muted">Login</dt>
          <dd className="m-0 break-words">{identityLabel(a)}</dd>
          <dt className="text-muted">Pasta</dt>
          <dd className="m-0 flex min-w-0 items-start gap-1">
            <code className="min-w-0 font-mono text-xs font-normal break-all text-fg-2 select-text">{a.dir}</code>
            {a.dir_exists && <IconButton icon={FolderOpen} label="Abrir a pasta no Explorer" size={22} className="-mt-0.5" onClick={() => void chamar("reveal")} />}
          </dd>
          <dt className="text-muted">Modelo padrão</dt>
          <dd className="m-0">{a.default_model ?? "(do CLI)"}</dd>
          <dt className="text-muted">Pastas</dt>
          <dd className="m-0">
            {a.rules.length === 0 ? (
              <span className="text-muted">{a.is_default ? "todas sem regra (conta padrão)" : "nenhuma regra"}</span>
            ) : (
              <ul className="m-0 list-none p-0">
                {a.rules.map((r) => (
                  <li key={r}>
                    <code className="font-mono text-xs font-normal break-all text-fg-2 select-text">{r}</code>
                  </li>
                ))}
              </ul>
            )}
          </dd>
        </dl>
        <div>{limites}</div>
      </div>

      {/* Hierarquia: o PRIMÁRIO só aparece quando a conta precisa dele — "Fazer login" numa conta
          sem login. Antes todo cartão tinha um "Conectar conta" primário (4 primários na tela) e
          nada destacava a conta que de fato precisava de atenção. Logada, a ação principal é
          editar; refazer o login vira sutil. O destrutivo tem a borda vermelha. Nada de `ghost`
          aqui: sem borda, estes viravam rótulo. */}
      <ButtonRow className="mt-3 border-t border-line pt-3">
        {!logado && (
          <Button variant="primary" size="sm" icon={Link} loading={a.login_in_progress} onClick={() => void chamar("login")}>
            {a.login_in_progress ? "Login em andamento…" : "Fazer login"}
          </Button>
        )}
        <Button variant="secondary" size="sm" icon={editing ? X : Pencil} onClick={() => setEditing((v) => !v)} aria-expanded={editing}>
          {editing ? "Fechar edição" : "Editar"}
        </Button>
        {logado && (
          <Button variant="subtle" size="sm" icon={Link} disabled={a.login_in_progress} onClick={() => void chamar("login")}>
            Refazer login
          </Button>
        )}
        <Button variant="subtle" size="sm" icon={RefreshCw} loading={busy} onClick={() => void chamar("status")} title="Roda “claude auth status” nesta conta">
          Status oficial
        </Button>
        {!a.is_default && (
          <Button variant="subtle" size="sm" icon={Star} onClick={() => void chamar("default")}>
            Tornar padrão
          </Button>
        )}
        <span className="flex-1" />
        {!a.is_default && (
          <Button variant="danger-outline" size="sm" icon={Trash2} onClick={() => setConfirmRemove(true)}>
            Remover
          </Button>
        )}
      </ButtonRow>

      {statusJson && (
        <div className="mt-3">
          <div className="mb-1 flex items-center gap-2">
            <strong className="text-sm">claude auth status</strong>
            <IconButton icon={X} label="Fechar" size={22} onClick={() => setStatusJson(null)} />
          </div>
          <pre className="max-h-64 overflow-auto rounded-sm bg-surface-2 p-2.5 font-mono text-xs break-all whitespace-pre-wrap select-text">{statusJson}</pre>
        </div>
      )}

      <AnimatePresence>{editing && <EditAccount account={a} onDone={() => setEditing(false)} />}</AnimatePresence>

      <ConfirmModal
        open={confirmRemove}
        onClose={() => setConfirmRemove(false)}
        onConfirm={() => void chamar("remove")}
        title={`Remover a conta “${a.name}”?`}
        description="A conta sai do app. A pasta de configuração dela (e todo o histórico) é mantida no disco."
        confirmLabel="Sim, remover"
        cancelLabel="Não"
        variant="danger"
        icon={Trash2}
      />
    </GlassCard>
  );
}

/* =============================================================================================
   Regras e overrides
   ============================================================================================= */

function RulesSection() {
  const accounts = useApp((s) => s.accounts);
  const config = useApp((s) => s.config);
  const colorOf = useApp((s) => s.colorOf);
  const nomeDe = (id: string) => accounts.find((a) => a.id === id)?.name ?? id;
  const [prefix, setPrefix] = useState("");
  const [account, setAccount] = useState("");

  useEffect(() => {
    if (!account && accounts.length) setAccount((accounts.find((a) => !a.is_default) ?? accounts[0]!).id);
  }, [accounts, account]);

  const regras = config?.rules ?? [];

  return (
    <Section title="Regras de pasta" description="Projetos dentro da pasta usam a conta indicada. Vence o prefixo mais longo; o override manual vence tudo.">
      <GlassCard level={2} className="overflow-hidden rounded-lg">
        <table className="w-full border-collapse text-sm">
          <thead>
            <tr className="border-b border-line bg-surface-2 text-left text-xs text-muted">
              <th className="px-3 py-2 font-semibold">Pasta</th>
              <th className="px-3 py-2 font-semibold">Conta</th>
              <th className="px-3 py-2" />
            </tr>
          </thead>
          <tbody>
            {regras.length === 0 && (
              <tr>
                <td colSpan={3} className="px-3 py-3 text-muted">
                  Nenhuma regra: tudo vai para a conta padrão.
                </td>
              </tr>
            )}
            {regras.map((r) => (
              <tr key={r.prefix} className="border-b border-line last:border-0 hover:bg-row-hover">
                <td className="px-3 py-2">
                  <code className="font-mono text-xs font-normal break-all select-text">{r.prefix}</code>
                </td>
                <td className="px-3 py-2">
                  <span className="flex items-center gap-1.5">
                    <Dot color={colorOf(r.account)} size={8} />
                    {nomeDe(r.account)}
                  </span>
                </td>
                <td className="px-3 py-2 text-right">
                  <IconButton
                    icon={Trash2}
                    label="Remover regra"
                    tone="danger"
                    size={24}
                    onClick={() => void api.removeRule(r.prefix).catch((e) => fail("Remover regra", e))}
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </GlassCard>
      <div className="flex flex-wrap items-end gap-2">
        <TextInput className="min-w-[240px] flex-1" aria-label="Pasta da nova regra" placeholder={"C:\\caminho\\da\\pasta"} value={prefix} onChange={(e) => setPrefix(e.target.value)} />
        <Select value={account} onChange={setAccount} options={accounts.map((a) => ({ value: a.id, label: a.name }))} ariaLabel="Conta" />
        <Button
          variant="secondary"
          icon={Plus}
          disabled={!prefix.trim()}
          onClick={() =>
            void api
              .addRule(prefix.trim(), account)
              .then(() => setPrefix(""))
              .catch((e) => fail("Adicionar regra", e))
          }
        >
          Adicionar regra
        </Button>
      </div>
    </Section>
  );
}

function OverridesSection() {
  const accounts = useApp((s) => s.accounts);
  const config = useApp((s) => s.config);
  const colorOf = useApp((s) => s.colorOf);
  const nomeDe = (id: string) => accounts.find((a) => a.id === id)?.name ?? id;
  const [project, setProject] = useState("");
  const [account, setAccount] = useState("");

  useEffect(() => {
    if (!account && accounts.length) setAccount(accounts[0]!.id);
  }, [accounts, account]);

  const ov = useMemo(() => Object.entries(config?.overrides ?? {}), [config]);

  return (
    <Section title="Overrides por projeto" description="Força uma pasta exata a usar uma conta, ignorando as regras.">
      <GlassCard level={2} className="overflow-hidden rounded-lg">
        <table className="w-full border-collapse text-sm">
          <tbody>
            {ov.length === 0 && (
              <tr>
                <td colSpan={3} className="px-3 py-3 text-muted">
                  Nenhum override.
                </td>
              </tr>
            )}
            {ov.map(([p, a]) => (
              <tr key={p} className="border-b border-line last:border-0 hover:bg-row-hover">
                <td className="px-3 py-2">
                  <code className="font-mono text-xs font-normal break-all select-text">{p}</code>
                </td>
                <td className="px-3 py-2">
                  <span className="flex items-center gap-1.5">
                    <Dot color={colorOf(a)} size={8} />
                    {nomeDe(a)}
                  </span>
                </td>
                <td className="px-3 py-2 text-right">
                  <IconButton
                    icon={Trash2}
                    label="Remover override"
                    tone="danger"
                    size={24}
                    onClick={() => void api.setOverride(p, null).catch((e) => fail("Remover override", e))}
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </GlassCard>
      <div className="flex flex-wrap items-end gap-2">
        <TextInput
          className="min-w-[240px] flex-1"
          aria-label="Pasta exata do projeto"
          placeholder={"C:\\pasta\\exata\\do\\projeto"}
          value={project}
          onChange={(e) => setProject(e.target.value)}
        />
        <Select value={account} onChange={setAccount} options={accounts.map((a) => ({ value: a.id, label: a.name }))} ariaLabel="Conta" />
        <Button
          variant="secondary"
          icon={Plus}
          disabled={!project.trim()}
          onClick={() => {
            if (!project.trim()) {
              toast.error("Informe a pasta do projeto.");
              return;
            }
            void api
              .setOverride(project.trim(), account)
              .then(() => setProject(""))
              .catch((e) => fail("Definir override", e));
          }}
        >
          Definir
        </Button>
      </div>
    </Section>
  );
}

/* =============================================================================================
   Página
   ============================================================================================= */

export function AccountsPage() {
  const accounts = useApp((s) => s.accounts);
  const config = useApp((s) => s.config);
  const [adding, setAdding] = useState(false);

  return (
    // `<Page>` resolve a rolagem (o painel da aba é `overflow-hidden`) e a camada de conteúdo
    // sobre o Mica. Ver o comentário do componente.
    <Page>
      <>
      <CardHeader
        icon={Users}
        title="Contas"
        subtitle="Cada conta usa a própria pasta de configuração (CLAUDE_CONFIG_DIR), com login, histórico e plano separados."
        className="px-0 pt-0"
        actions={
          <Button variant={adding ? "subtle" : "primary"} icon={adding ? X : Plus} onClick={() => setAdding((v) => !v)} aria-expanded={adding}>
            {adding ? "Cancelar" : "Adicionar conta"}
          </Button>
        }
      />
      <AnimatePresence>{adding && <AddAccountForm onDone={() => setAdding(false)} />}</AnimatePresence>

      <div className="flex flex-col gap-3.5">
        {accounts.map((a, i) => (
          <AccountCard key={a.id} account={a} index={i} />
        ))}
      </div>

      <RulesSection />
      <OverridesSection />

      {config && (
        <Section title="Configuração">
          <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-3.5 gap-y-1.5 text-sm">
            <dt className="text-muted">Arquivo</dt>
            <dd className="m-0">
              <code className="font-mono text-xs break-all select-text">{config.config_path}</code>
            </dd>
            <dt className="text-muted">claude.exe</dt>
            <dd className="m-0">
              {config.claude_exe ? (
                <span className="flex items-center gap-1.5">
                  <CircleCheck size={13} className="shrink-0 text-ok-text" />
                  <code className="font-mono text-xs break-all select-text">{config.claude_exe}</code>
                </span>
              ) : (
                <ErrorBox>{config.claude_exe_error ?? "não encontrado"}</ErrorBox>
              )}
            </dd>
          </dl>
          </Section>
        )}
      </>
    </Page>
  );
}
