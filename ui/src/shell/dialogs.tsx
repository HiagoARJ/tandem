/**
 * Os dois diálogos da barra lateral: **Abrir pasta** e **Copiar histórico para outra conta**.
 *
 * Porte de `ui-leptos/src/sidebar/open_folder.rs` e `copy_project.rs`, com o mesmo fluxo e os
 * mesmos textos. O que muda é só a camada visual (vidro nível 4, animação de entrada e saída).
 */

import { useEffect, useRef, useState } from "react";
import { FolderOpen, FolderPlus, Copy as CopyIcon, FolderSymlink } from "lucide-react";
import { toast } from "sonner";
import { api, errMsg, events, listen } from "../lib/tauri";
import { migratePercent, reasonText, type CopyPlanView, type MigrateProgress, type PickedFolder } from "../lib/types";
import { fail, useApp } from "../stores/app";
import { Modal } from "../components/Modal";
import { Button } from "../components/Button";
import { Meter } from "../components/Meter";
import { Dot } from "../components/Badge";
import { Notice } from "../components/Glass";
import { Field, Select } from "../components/controls";
import { formatBytes } from "../lib/format";

/* =============================================================================================
   Abrir pasta
   ============================================================================================= */

/** Botão que abre o seletor nativo de pasta. Passa o resultado para `onPicked`. */
export function PickFolderButton({
  onPicked,
  label = "Abrir pasta",
  primary,
}: {
  onPicked: (f: PickedFolder) => void;
  label?: string;
  /** É a ação principal da tela (tela inicial). Na barra lateral fica secundário. */
  primary?: boolean;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <Button
      variant={primary ? "primary" : "secondary"}
      size="sm"
      icon={FolderPlus}
      loading={busy}
      className="w-full"
      title="Escolher uma pasta e começar uma conversa nela"
      onClick={async () => {
        if (busy) return;
        setBusy(true);
        try {
          const f = await api.pickFolder();
          // `null` = o usuário fechou o diálogo. Não é erro.
          if (f) onPicked(f);
        } catch (e) {
          fail("Abrir pasta", e);
        } finally {
          setBusy(false);
        }
      }}
    >
      {label}
    </Button>
  );
}

/** Confirmação da pasta escolhida: mostra a conta sugerida, deixa trocar e abre a conversa. */
export function OpenFolderDialog({ picked, onClose }: { picked: PickedFolder | null; onClose: () => void }) {
  const accounts = useApp((s) => s.accounts);
  const colorOf = useApp((s) => s.colorOf);
  const open = useApp((s) => s.open);
  const reloadTree = useApp((s) => s.reloadTree);
  const reloadAccounts = useApp((s) => s.reloadAccounts);
  const [conta, setConta] = useState("");
  const [busy, setBusy] = useState(false);

  // Cada pasta nova volta para a conta sugerida pelas regras.
  useEffect(() => {
    if (picked) setConta(picked.account);
  }, [picked]);

  const confirmar = async (comecar: boolean) => {
    if (!picked) return;
    setBusy(true);
    try {
      const salvo = await api.openFolder(picked.path, conta);
      void reloadTree();
      void reloadAccounts();
      if (comecar) {
        open({ kind: "chat", target: { account: salvo.account, project: salvo.path, session: null } });
      } else {
        toast.success(`Pasta '${salvo.name}' adicionada à conta ${salvo.account}.`);
      }
      onClose();
    } catch (e) {
      fail("Abrir pasta", e);
    } finally {
      setBusy(false);
    }
  };

  const trocou = !!picked && conta !== picked.account;

  return (
    <Modal
      open={!!picked}
      onClose={onClose}
      title="Abrir pasta"
      description="A conversa roda nesta pasta (é o diretório de trabalho do Claude). A pasta fica salva e volta na próxima abertura do app."
      icon={FolderOpen}
      locked={busy}
      footer={
        <>
          <Button variant="subtle" onClick={onClose} disabled={busy}>
            Cancelar
          </Button>
          <Button variant="secondary" onClick={() => void confirmar(false)} disabled={busy}>
            Só adicionar à lista
          </Button>
          <Button variant="primary" onClick={() => void confirmar(true)} loading={busy} data-autofocus>
            Abrir conversa
          </Button>
        </>
      }
    >
      {picked && (
        <div className="flex flex-col gap-3">
          <Field label="Pasta">
            <code className="rounded-sm bg-surface-2 px-2 py-1.5 font-mono text-sm break-all text-fg-2 select-text">{picked.path}</code>
          </Field>
          <Field label="Conta" hint={`Sugerida por: ${reasonText(picked.reason)}`}>
            <div className="flex items-center gap-2">
              <Dot color={colorOf(conta)} />
              <Select value={conta} onChange={setConta} options={accounts.map((a) => ({ value: a.id, label: a.name }))} ariaLabel="Conta" />
            </div>
          </Field>
          {trocou && <Notice tone="info">Trocar aqui grava um override manual só para esta pasta.</Notice>}
          {picked.known && <Notice tone="warn">Esta pasta (ou uma subpasta dela) já tem histórico. Nada é perdido: ela só é fixada na lista.</Notice>}
        </div>
      )}
    </Modal>
  );
}

/* =============================================================================================
   Copiar histórico entre contas
   ============================================================================================= */

export interface CopyTarget {
  project: string;
  name: string;
  from: string;
}

type Step = { s: "choose" } | { s: "preview"; plan: CopyPlanView } | { s: "running" } | { s: "done"; log: string[] };

export function CopyProjectDialog({ target, onClose }: { target: CopyTarget | null; onClose: () => void }) {
  const accounts = useApp((s) => s.accounts);
  const account = useApp((s) => s.account);
  const colorOf = useApp((s) => s.colorOf);
  const reloadTree = useApp((s) => s.reloadTree);
  const [to, setTo] = useState("");
  const [step, setStep] = useState<Step>({ s: "choose" });
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<MigrateProgress | null>(null);
  // Identifica ESTA operação nos eventos `migrate-progress` (o backend também emite o progresso
  // da criação de conta, com outro `job`).
  const job = useRef(`copy-${Date.now()}`);

  // Cada abertura começa do zero, na primeira conta diferente da origem.
  useEffect(() => {
    if (!target) return;
    job.current = `copy-${Date.now()}`;
    setStep({ s: "choose" });
    setProgress(null);
    setTo(accounts.find((a) => a.id !== target.from)?.id ?? "");
    // `accounts` de propósito fora das dependências: trocar de conta no meio do diálogo não deve
    // reiniciar o passo em que o usuário está.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [target]);

  useEffect(() => {
    const p = listen<MigrateProgress>(events.MIGRATE_PROGRESS, (e) => {
      if (e.job === job.current) setProgress(e);
    });
    return () => void p.then((un) => un());
  }, []);

  const destNome = account(to)?.name ?? to;

  const verPrevia = async () => {
    if (!target) return;
    if (!to || to === target.from) {
      toast.error("Escolha uma conta de destino diferente da atual.");
      return;
    }
    setBusy(true);
    try {
      setStep({ s: "preview", plan: await api.planProjectCopy(target.project, target.from, to) });
    } catch (e) {
      fail("Prévia da cópia", e);
    } finally {
      setBusy(false);
    }
  };

  const copiar = async () => {
    if (!target) return;
    setBusy(true);
    setStep({ s: "running" });
    try {
      const log = await api.applyProjectCopy(job.current, target.project, target.from, to);
      void reloadTree();
      setStep({ s: "done", log });
    } catch (e) {
      toast.error("Cópia", { description: errMsg(e) });
      setStep({ s: "choose" });
    } finally {
      setBusy(false);
    }
  };

  const gravarOverride = async () => {
    if (!target) return;
    try {
      await api.setOverride(target.project, to);
      toast.success(`'${target.name}' agora usa a conta ${destNome}.`);
      void reloadTree();
      onClose();
    } catch (e) {
      fail("Override", e);
    }
  };

  const fromNome = target ? (account(target.from)?.name ?? target.from) : "";

  return (
    <Modal
      open={!!target}
      onClose={onClose}
      width={660}
      icon={CopyIcon}
      locked={step.s === "running"}
      title={target ? `Copiar histórico de “${target.name}”` : ""}
      description={`De ${fromNome} para outra conta. O original continua onde está: nada é movido nem sobrescrito.`}
    >
      {target && (
        <div className="flex flex-col gap-3">
          <div className="flex items-end gap-2">
            <Field label="Copiar para" className="flex-1">
              <div className="flex items-center gap-2">
                <Dot color={colorOf(to)} />
                <Select
                  value={to}
                  onChange={(v) => {
                    setTo(v);
                    setStep({ s: "choose" });
                  }}
                  options={accounts.filter((a) => a.id !== target.from).map((a) => ({ value: a.id, label: a.name }))}
                  ariaLabel="Conta de destino"
                  className="flex-1"
                />
              </div>
            </Field>
            {step.s === "choose" && (
              <Button variant="primary" onClick={() => void verPrevia()} loading={busy}>
                Ver o que será copiado
              </Button>
            )}
          </div>

          {step.s === "preview" &&
            (() => {
              const p = step.plan;
              const vazio = p.actions.length === 0;
              return (
                <div className="flex flex-col gap-2.5">
                  {vazio ? (
                    <Notice tone="warn">Nada a copiar: o destino já tem tudo deste projeto.</Notice>
                  ) : (
                    <>
                      <p className="text-sm text-fg-2">
                        {p.sessions.length} conversa(s) · {p.files} arquivo(s) · {formatBytes(p.bytes)}
                      </p>
                      <ul className="max-h-60 overflow-y-auto rounded-sm bg-surface-2 p-2 pl-5 font-mono text-xs text-muted">
                        {p.actions.map((a, i) => (
                          <li key={i} className="list-disc">
                            {a}
                          </li>
                        ))}
                      </ul>
                      {p.already_there && <Notice tone="warn">O destino já tem conversas desta pasta. Só o que falta será copiado.</Notice>}
                    </>
                  )}
                  <div className="flex items-center gap-2">
                    <Button variant="primary" disabled={vazio} onClick={() => void copiar()}>
                      Copiar agora
                    </Button>
                    <Button variant="subtle" onClick={onClose}>
                      Cancelar
                    </Button>
                  </div>
                </div>
              );
            })()}

          {step.s === "running" && (
            <div className="flex flex-col gap-2">
              <Meter percent={progress ? migratePercent(progress) : 0} height={8} label="Progresso da cópia" className="w-full" />
              <div className="text-sm">
                {progress && progress.total_actions > 0 ? `${progress.action}/${progress.total_actions} · ${progress.label}` : (progress?.label ?? "preparando…")}
              </div>
              <div className="text-xs text-muted">
                {progress
                  ? `${progress.files_done} de ${progress.files_total} arquivo(s) · ${formatBytes(progress.bytes_done)} de ${formatBytes(progress.bytes_total)}`
                  : ""}
              </div>
              <div className="text-xs text-muted">Pode demorar: não feche o app.</div>
            </div>
          )}

          {step.s === "done" && (
            <div className="flex flex-col gap-2.5">
              <Notice tone="ok">{`Cópia concluída para ${destNome}.`}</Notice>
              <ul className="max-h-60 overflow-y-auto rounded-sm bg-surface-2 p-2 pl-5 font-mono text-xs text-muted">
                {step.log.map((l, i) => (
                  <li key={i} className="list-disc">
                    {l}
                  </li>
                ))}
              </ul>
              <p className="text-sm text-fg-2">
                Quer que a pasta passe a usar {destNome}? Isso grava um override manual; sem ele, o projeto continua na conta atual e a cópia fica só
                guardada.
              </p>
              <div className="flex items-center gap-2">
                <Button variant="primary" icon={FolderSymlink} onClick={() => void gravarOverride()}>
                  {`Usar ${destNome} nesta pasta`}
                </Button>
                <Button variant="subtle" onClick={onClose}>
                  Deixar como está
                </Button>
              </div>
            </div>
          )}
        </div>
      )}
    </Modal>
  );
}
