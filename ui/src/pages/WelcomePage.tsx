/**
 * Tela inicial (nenhuma aba aberta). Porte de `Welcome` em `ui-leptos/src/app.rs`, reorganizada
 * na revisão de UX para responder "o que eu faço agora?":
 *
 * 1. **Continuar** — as conversas mais recentes de todas as contas, a um clique (antes era
 *    preciso caçar na barra lateral);
 * 2. **Contas** — um cartão por conta com 5h/semanal e UMA ação que faz sentido para ela:
 *    "Fazer login" se não tem login, "Nova conversa em <projeto mais recente>" se tem;
 * 3. **Começar** — "Abrir pasta" (a ação da tela), Contas e Consumo.
 *
 * Os limites vêm da mesma fonte da barra de status (`useEffectiveLimits`, do módulo de métricas).
 */

import { motion } from "motion/react";
import { Link, MessageSquarePlus, PieChart, Users } from "lucide-react";
import { useMemo, useState, type CSSProperties } from "react";
import { toast } from "sonner";
import { staggerCards, viewVariants } from "../lib/motion";
import { api } from "../lib/tauri";
import { baseName, parseMs, relTime } from "../lib/format";
import { hasLogin, identityLabel, isTempProject, type AccountView, type PickedFolder } from "../lib/types";
import { fail, useApp } from "../stores/app";
import { Badge, Dot } from "../components/Badge";
import { Button } from "../components/Button";
import { EmptyState, GlassCard } from "../components/Glass";
import { MiniLimits } from "../components/Meter";
import { OpenFolderDialog, PickFolderButton } from "../shell/dialogs";
import { useEffectiveLimits } from "../dashboard/store";

/** Quantas conversas recentes a tela inicial mostra. */
const RECENTES = 6;

function AccountCard({ a, index }: { a: AccountView; index: number }) {
  const tree = useApp((s) => s.tree);
  const open = useApp((s) => s.open);
  const reloadAccounts = useApp((s) => s.reloadAccounts);
  const limites = useEffectiveLimits(a.id, a.limits);
  const logado = hasLogin(a);
  // Projeto mais recente desta conta que não é rascunho (a árvore já vem por recência).
  const projeto = tree.find((t) => t.account === a.id)?.projects.find((p) => !isTempProject(p));

  return (
    <GlassCard
      level={2}
      lustre
      accent={a.color}
      className="flex min-w-0 flex-col gap-2 p-4 text-left"
      initial={{ opacity: 0, y: 12 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ delay: staggerCards(index) }}
    >
      <div className="flex min-w-0 items-center gap-2">
        <Dot color={a.color} size={10} />
        <strong className="ellipsis text-base font-semibold text-fg">{a.name}</strong>
        {a.is_default && <Badge tone="acc">padrão</Badge>}
      </div>
      <div className="ellipsis text-xs text-muted" title={identityLabel(a)}>
        {identityLabel(a)}
      </div>
      {logado ? <MiniLimits limits={limites} /> : <span className="text-xs text-warn-text">Sem login: as conversas desta conta não rodam.</span>}
      <div className="mt-1">
        {!logado ? (
          <Button
            variant="accent"
            size="sm"
            icon={Link}
            disabled={a.login_in_progress}
            onClick={() =>
              void api
                .loginAccount(a.id)
                .then(() => {
                  toast.info("Login aberto numa janela do terminal. Conclua no navegador.");
                  void reloadAccounts();
                })
                .catch((e) => fail("Login", e))
            }
          >
            {a.login_in_progress ? "Login em andamento…" : "Fazer login"}
          </Button>
        ) : projeto ? (
          <Button
            variant="accent"
            size="sm"
            icon={MessageSquarePlus}
            title={projeto.path}
            className="max-w-full"
            onClick={() => open({ kind: "chat", target: { account: a.id, project: projeto.path, session: null } })}
          >
            <span className="ellipsis">{`Nova conversa em ${projeto.name}`}</span>
          </Button>
        ) : (
          <span className="text-xs text-muted">Nenhum projeto ainda: use “Abrir pasta”.</span>
        )}
      </div>
    </GlassCard>
  );
}

export function WelcomePage() {
  const accounts = useApp((s) => s.accounts);
  const tree = useApp((s) => s.tree);
  const open = useApp((s) => s.open);
  const [picked, setPicked] = useState<PickedFolder | null>(null);

  // As conversas mais recentes de todas as contas (sem arquivadas).
  const recentes = useMemo(() => {
    const todas = tree.flatMap((acc) =>
      acc.projects.flatMap((p) => p.sessions.filter((s) => !s.archived).map((s) => ({ s, project: p.path, color: acc.color, conta: acc.name }))),
    );
    return todas.sort((x, y) => (parseMs(y.s.updated) ?? 0) - (parseMs(x.s.updated) ?? 0)).slice(0, RECENTES);
  }, [tree]);

  return (
    <motion.div variants={viewVariants} initial="initial" animate="animate" className="flex min-h-full flex-col items-center justify-center gap-4 px-6 py-8">
      {/* Placa de vidro: este texto fica direto sobre o Mica, e o Mica é o papel de parede do
          usuário. Sem a placa, num papel de parede claro o contraste cai para 1,1:1. */}
      <GlassCard level={2} lustre className="flex w-full max-w-[880px] flex-col items-center gap-1.5 px-8 py-5 text-center">
        <h1 className="text-3xl font-bold tracking-tight text-fg">Tandem</h1>
        <p className="max-w-lg text-base text-fg-2">Continue uma conversa recente, ou comece uma nova em um projeto.</p>
      </GlassCard>

      {recentes.length > 0 && (
        <GlassCard level={2} className="w-full max-w-[880px] p-2">
          <h2 className="px-2 pt-1 pb-1.5 text-xs font-semibold tracking-wide text-muted uppercase">Continuar</h2>
          <ul className="m-0 grid list-none grid-cols-1 gap-0.5 p-0 md:grid-cols-2">
            {recentes.map(({ s, project, color, conta }) => (
              <li key={`${s.account}:${s.id}`} className="min-w-0">
                <button
                  type="button"
                  onClick={() => open({ kind: "chat", target: { account: s.account, project, session: { id: s.id, path: s.path, title: s.title } } })}
                  title={s.first_prompt ?? s.title}
                  className="flex w-full min-w-0 cursor-pointer items-center gap-2.5 rounded-md px-2 py-1.5 text-left transition-colors hover:bg-row-hover"
                  style={{ "--acc": color } as CSSProperties}
                >
                  <Dot color={color} size={8} title={conta} />
                  <span className="min-w-0 flex-1">
                    <span className="ellipsis block text-sm text-fg">{s.title}</span>
                    <span className="ellipsis block text-2xs text-muted">{`${conta} · ${baseName(project)}`}</span>
                  </span>
                  <span className="tabular shrink-0 text-2xs text-muted">{relTime(s.updated)}</span>
                </button>
              </li>
            ))}
          </ul>
        </GlassCard>
      )}

      {accounts.length === 0 ? (
        <EmptyState
          icon={Users}
          title="Nenhuma conta configurada"
          description="Cada conta roda em uma pasta de configuração própria, com login e plano separados."
          action={
            <Button variant="primary" icon={Users} onClick={() => open({ kind: "accounts" })}>
              Gerenciar contas
            </Button>
          }
        />
      ) : (
        <div className="grid w-full max-w-[880px] grid-cols-[repeat(auto-fill,minmax(240px,1fr))] gap-3">
          {accounts.map((a, i) => (
            <AccountCard key={a.id} a={a} index={i} />
          ))}
        </div>
      )}

      <div className="flex flex-wrap items-center justify-center gap-2">
        <div className="w-[170px]">
          <PickFolderButton onPicked={setPicked} label="Abrir pasta" primary />
        </div>
        <Button variant="secondary" size="sm" icon={Users} onClick={() => open({ kind: "accounts" })}>
          Contas
        </Button>
        <Button variant="secondary" size="sm" icon={PieChart} onClick={() => open({ kind: "usage" })}>
          Consumo
        </Button>
      </div>
      <p className="veil m-0 px-3 py-1.5 text-center text-xs text-muted">
        <kbd>Ctrl+T</kbd> nova conversa · <kbd>Ctrl+F</kbd> buscar · <kbd>Ctrl+B</kbd> barra lateral · <kbd>Ctrl+Tab</kbd> trocar de aba
      </p>

      <OpenFolderDialog picked={picked} onClose={() => setPicked(null)} />
    </motion.div>
  );
}
