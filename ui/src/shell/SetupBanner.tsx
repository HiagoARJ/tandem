/**
 * Faixa de **primeira execução**. Porte de `ui-leptos/src/setup.rs`, mesmos dois casos e mesmos
 * textos:
 *
 * 1. **`claude.exe` não encontrado** — o app não embute o agente, ele inicia o CLI oficial. Sem
 *    isso nada roda, então a faixa fica em destaque e traz o seletor nativo, um campo para colar
 *    o caminho e o botão de tentar a detecção automática de novo. O backend valida (roda
 *    `claude --version` e exige "Claude Code" na saída) antes de gravar.
 * 2. **Nenhuma conta conectada** — faixa discreta com atalho para a tela "Contas".
 *
 * Com os dois resolvidos, não renderiza nada.
 */

import { AnimatePresence, motion } from "motion/react";
import { FolderSearch, RefreshCw, TriangleAlert, UserRoundX } from "lucide-react";
import { useMemo, useState } from "react";
import { toast } from "sonner";
import { api, pickExecutable } from "../lib/tauri";
import { fail, useApp } from "../stores/app";
import { Button } from "../components/Button";
import { TextInput } from "../components/controls";
import { collapseVariants, reflow } from "../lib/motion";

export function SetupBanner() {
  const config = useApp((s) => s.config);
  const accounts = useApp((s) => s.accounts);
  const reloadAccounts = useApp((s) => s.reloadAccounts);
  const reloadTree = useApp((s) => s.reloadTree);
  const open = useApp((s) => s.open);
  const [manual, setManual] = useState("");
  const [busy, setBusy] = useState(false);
  // "Depois eu configuro": esconde só a faixa de contas, que não impede navegar no histórico.
  const [hideAccounts, setHideAccounts] = useState(false);

  const faltaExe = !!config && !config.claude_exe;
  const semLogin = useMemo(() => accounts.length > 0 && accounts.every((a) => !a.has_credentials), [accounts]);

  /** Grava um caminho (ou `null` = detecção automática) e avisa o resultado. */
  const aplicar = async (path: string | null) => {
    if (busy) return;
    setBusy(true);
    try {
      const c = await api.setClaudePath(path);
      setManual("");
      toast.success(`Claude Code ${c.version} em ${c.path}${c.auto ? " (encontrado automaticamente)" : ""}.`);
      // `config-changed` já recarrega tudo, mas pedimos para não depender do evento.
      void reloadAccounts();
      void reloadTree();
    } catch (e) {
      fail("Caminho recusado", e);
    } finally {
      setBusy(false);
    }
  };

  const procurar = async () => {
    if (busy) return;
    try {
      const p = await pickExecutable();
      if (p) await aplicar(p);
    } catch (e) {
      fail("Seletor de arquivo", e);
    }
  };

  return (
    <AnimatePresence initial={false}>
      {faltaExe && (
        <motion.div
          key="exe"
          variants={collapseVariants}
          initial="initial"
          animate="animate"
          exit="exit"
          transition={reflow}
          role="alert"
          className="shrink-0 overflow-hidden border-b border-danger-text/30 bg-danger-soft"
        >
          <div className="flex items-start gap-3 px-4 py-2.5">
            <TriangleAlert size={18} className="mt-0.5 shrink-0 text-danger-text" />
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <strong className="text-base font-semibold text-fg">O Claude Code (claude.exe) não foi encontrado</strong>
              <span className="text-sm text-fg-2">
                O Tandem não embute o agente: ele inicia o CLI oficial. Escolha o executável para continuar.
              </span>
              {config?.claude_exe_error && <span className="font-mono text-xs break-words text-danger-text select-text">{config.claude_exe_error}</span>}
              <div className="mt-1.5 flex flex-wrap items-center gap-2">
                <Button variant="primary" size="sm" icon={FolderSearch} disabled={busy} onClick={() => void procurar()}>
                  Procurar claude.exe…
                </Button>
                <TextInput
                  className="h-8 min-w-[280px] flex-1 text-sm"
                  placeholder="ou cole o caminho, ex.: C:\Users\voce\.local\bin\claude.exe"
                  value={manual}
                  onChange={(e) => setManual(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void aplicar(manual);
                  }}
                />
                <Button variant="secondary" size="sm" disabled={busy || !manual.trim()} onClick={() => void aplicar(manual)}>
                  Usar
                </Button>
                <Button
                  variant="subtle"
                  size="sm"
                  icon={RefreshCw}
                  disabled={busy}
                  title="Procurar de novo no PATH e em ~/.local/bin"
                  onClick={() => void aplicar(null)}
                >
                  Detectar de novo
                </Button>
              </div>
            </div>
          </div>
        </motion.div>
      )}

      {!faltaExe && semLogin && !hideAccounts && (
        <motion.div
          key="login"
          variants={collapseVariants}
          initial="initial"
          animate="animate"
          exit="exit"
          transition={reflow}
          className="shrink-0 overflow-hidden border-b border-line bg-info-soft"
        >
          <div className="flex items-center gap-3 px-4 py-2">
            <UserRoundX size={17} className="shrink-0 text-info-text" />
            <div className="flex min-w-0 flex-1 flex-col">
              <strong className="text-base font-semibold text-fg">Nenhuma conta conectada</strong>
              <span className="text-sm text-fg-2">
                Faça o login de pelo menos uma conta para começar uma conversa. O histórico já existente continua visível.
              </span>
            </div>
            <Button variant="primary" size="sm" onClick={() => open({ kind: "accounts" })}>
              Abrir Contas
            </Button>
            <Button variant="subtle" size="sm" onClick={() => setHideAccounts(true)}>
              Depois
            </Button>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
