/**
 * Limite de consumo: o teto que o usuário escolhe para PARAR as conversas de uma conta
 * (`commands/guard.rs`). É irmão dos alertas, com uma diferença que a tela precisa deixar clara:
 * alerta avisa, limite interrompe.
 *
 * O limite é POR CONTA: cada uma tem plano e folga próprios, então cada uma tem a sua linha,
 * com interruptor, tetos e botão de salvar independentes.
 */

import { Hand } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { errMsg, invoke, listen } from "../lib/tauri";
import { useApp } from "../stores/app";
import { Dot } from "../components/Badge";
import { Button } from "../components/Button";
import { CardHeader, GlassCard, Notice } from "../components/Glass";
import { Field, Switch, TextInput } from "../components/controls";

interface Blocked {
  account: string;
  kind: string;
  label: string;
  percent: number;
  threshold: number;
  resets_at: string | null;
}

interface AccountGuard {
  account: string;
  enabled: boolean;
  five_hour: number | null;
  seven_day: number | null;
}

interface GuardView {
  accounts: AccountGuard[];
  blocked: Blocked[];
}

const guardApi = {
  get: () => invoke<GuardView>("guard_get"),
  set: (account: string, enabled: boolean, five_hour: number | null, seven_day: number | null) =>
    invoke<GuardView>("guard_set", { account, enabled, five_hour, seven_day }),
};

/** "" -> null; "80" -> 80; fora de 1..100 -> erro. */
function teto(texto: string): number | null | "erro" {
  const t = texto.trim().replace("%", "");
  if (!t) return null;
  const n = Number(t);
  return Number.isInteger(n) && n >= 1 && n <= 100 ? n : "erro";
}

/** O limite de UMA conta. Guarda o próprio rascunho: editar uma conta não mexe na outra. */
function LinhaConta({ g, bloqueio, onSalvo }: { g: AccountGuard; bloqueio: Blocked | undefined; onSalvo: (v: GuardView) => void }) {
  const conta = useApp((s) => s.accounts.find((a) => a.id === g.account));
  const [ligado, setLigado] = useState(g.enabled);
  const [h5, setH5] = useState(g.five_hour?.toString() ?? "");
  const [sem, setSem] = useState(g.seven_day?.toString() ?? "");
  const [salvando, setSalvando] = useState(false);

  // O valor salvo mudou (esta linha salvou, ou a config mudou por fora): o rascunho acompanha.
  useEffect(() => {
    setLigado(g.enabled);
    setH5(g.five_hour?.toString() ?? "");
    setSem(g.seven_day?.toString() ?? "");
  }, [g.enabled, g.five_hour, g.seven_day]);

  const a = teto(h5);
  const b = teto(sem);
  const semTeto = ligado && a === null && b === null;
  const invalido = a === "erro" || b === "erro" || semTeto;
  const mudou = ligado !== g.enabled || (a === "erro" ? -1 : a) !== g.five_hour || (b === "erro" ? -1 : b) !== g.seven_day;
  const nome = conta?.name ?? g.account;

  const salvar = async () => {
    if (a === "erro" || b === "erro") return;
    setSalvando(true);
    try {
      onSalvo(await guardApi.set(g.account, ligado, a, b));
      toast.success(ligado ? `Limite de consumo da conta ${nome} salvo.` : `Limite de consumo da conta ${nome} desligado.`);
    } catch (e) {
      toast.error("Limite de consumo", { description: errMsg(e) });
    } finally {
      setSalvando(false);
    }
  };

  return (
    <div data-guard-conta={g.account} className="flex min-w-0 flex-col gap-2.5 border-t border-line pt-3 first:border-t-0 first:pt-0">
      <Switch
        checked={ligado}
        onChange={setLigado}
        label={
          <span className="flex items-center gap-1.5">
            <Dot color={conta?.color ?? "var(--text-3)"} />
            {nome}
          </span>
        }
        description="Parar as conversas desta conta ao atingir o teto"
      />
      {ligado && (
        <>
          <div className="grid grid-cols-2 gap-3">
            <Field label="Sessão de 5h (%)" hint="Vazio = não limita" error={a === "erro" ? "De 1 a 100" : undefined}>
              <TextInput value={h5} onChange={(e) => setH5(e.target.value)} placeholder="ex.: 80" inputMode="numeric" aria-label={`Teto da sessão de 5h da conta ${nome}`} />
            </Field>
            <Field label="Semanal (%)" hint="Vazio = não limita" error={b === "erro" ? "De 1 a 100" : undefined}>
              <TextInput value={sem} onChange={(e) => setSem(e.target.value)} placeholder="ex.: 90" inputMode="numeric" aria-label={`Teto semanal da conta ${nome}`} />
            </Field>
          </div>
          {semTeto && <p className="text-2xs text-warn-text">Informe um teto para pelo menos uma das janelas.</p>}
        </>
      )}
      {bloqueio && (
        <Notice tone="warn">
          <strong>Parada:</strong> {bloqueio.label} em {Math.round(bloqueio.percent)}% (teto {bloqueio.threshold}%)
          {bloqueio.resets_at &&
            ` · reinicia ${new Date(bloqueio.resets_at).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" })}`}
        </Notice>
      )}
      {mudou && (
        <div>
          <Button variant="primary" size="sm" onClick={() => void salvar()} loading={salvando} disabled={invalido}>
            Salvar limite de {nome}
          </Button>
        </div>
      )}
    </div>
  );
}

export function GuardPanel() {
  const [v, setV] = useState<GuardView | null>(null);
  const recarregar = useCallback(() => void guardApi.get().then(setV).catch(() => undefined), []);

  useEffect(() => {
    recarregar();
    // A thread do backend avisa quando uma conta bloqueia ou desbloqueia; contas novas ou
    // removidas chegam por `config-changed`.
    const a = listen("guard-changed", recarregar);
    const b = listen("config-changed", recarregar);
    return () => {
      void a.then((f) => f());
      void b.then((f) => f());
    };
  }, [recarregar]);

  return (
    <GlassCard level={2} className="flex min-w-0 flex-col" initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
      <CardHeader icon={Hand} title="Limite de consumo" subtitle="Um teto por conta: ao atingir, as conversas dela param" />
      <div className="flex min-w-0 flex-col gap-3 px-4 pb-4">
        {v?.accounts.map((g) => <LinhaConta key={g.account} g={g} bloqueio={v.blocked.find((x) => x.account === g.account)} onSalvo={setV} />)}
        <p className="border-t border-line pt-3 text-2xs leading-snug text-muted">
          Ao atingir o teto, as conversas em andamento são interrompidas e a conta recusa mensagens novas até a janela reiniciar ou o teto subir.
          Vale para o plano que a conversa está consumindo. A medição chega do Claude ao longo dos turnos, então um turno muito longo pode passar
          um pouco do teto antes de ser interrompido.
        </p>
      </div>
    </GlassCard>
  );
}
