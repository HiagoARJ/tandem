/**
 * Exportação (CSV/JSON) e preferências de alerta e notificação.
 *
 * Porte de `ui-leptos/src/dashboard/settings.rs`: as mesmas tabelas, os mesmos textos e as
 * mesmas validações. A exportação usa **os filtros atuais da tela**, o que é a razão de receber
 * o `FilterState` por prop em vez de ter filtro próprio.
 */

import { Bell, BellRing, Download, FolderOpen } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errMsg } from "../lib/tauri";
import { Button, ButtonRow } from "../components/Button";
import { CardHeader, GlassCard } from "../components/Glass";
import { Field, Select, Switch, TextInput } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import { metrics } from "./api";
import { toReportFilter, type FilterState } from "./Filters";
import { EXPORT_TABLES, type ExportFormat, type ExportTable, type Prefs } from "./types";

/* =============================================================================================
   Exportar
   ============================================================================================= */

export function ExportPanel({ filters }: { filters: FilterState }) {
  const [tabela, setTabela] = useState<ExportTable>("series");
  const [formato, setFormato] = useState<ExportFormat>("csv");
  const [caminho, setCaminho] = useState("");
  const [ocupado, setOcupado] = useState(false);
  const [ultimo, setUltimo] = useState<string | null>(null);

  const exportar = async () => {
    setOcupado(true);
    try {
      const out = await metrics.export(toReportFilter(filters), filters.gran, tabela, formato, caminho.trim() || null);
      setUltimo(out);
      toast.success("Exportado", { description: out });
    } catch (e) {
      toast.error("Exportar", { description: errMsg(e) });
    } finally {
      setOcupado(false);
    }
  };

  return (
    <GlassCard level={2} className="flex min-w-0 flex-col" initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
      <CardHeader
        icon={Download}
        title="Exportar"
        subtitle="Usa os filtros atuais: contas, projeto, modelo, período, granularidade e “só o declarado”"
      />
      <div className="flex min-w-0 flex-col gap-3 px-4 pb-4">
        <div className="flex flex-wrap gap-3">
          <Field label="Tabela" className="min-w-[200px] flex-1">
            <Select value={tabela} onChange={setTabela} options={EXPORT_TABLES} ariaLabel="Tabela a exportar" />
          </Field>
          <Field label="Formato" className="min-w-[110px]">
            <Select
              value={formato}
              onChange={setFormato}
              options={[
                { value: "csv" as ExportFormat, label: "CSV" },
                { value: "json" as ExportFormat, label: "JSON" },
              ]}
              ariaLabel="Formato"
            />
          </Field>
        </div>
        <Field label="Arquivo (vazio = pasta Downloads)">
          <TextInput value={caminho} onChange={(e) => setCaminho(e.target.value)} placeholder={"C:\\Users\\voce\\Downloads\\consumo.csv"} />
        </Field>
        <ButtonRow>
          <Button variant="secondary" icon={Download} onClick={() => void exportar()} loading={ocupado}>
            Exportar
          </Button>
          {ultimo && (
            <Tooltip content={ultimo}>
              <Button variant="subtle" icon={FolderOpen} onClick={() => void api.revealPath(ultimo).catch((e) => toast.error(errMsg(e)))}>
                Mostrar na pasta
              </Button>
            </Tooltip>
          )}
        </ButtonRow>
        <p className="text-xs text-muted">
          O CSV sai em RFC 4180 (vírgula, ponto decimal, CRLF) e traz as colunas <code className="font-mono">new_tokens</code> e{" "}
          <code className="font-mono">total</code> separadas — a primeira é o que pesa no plano, a segunda é tudo que a API processou.
        </p>
      </div>
    </GlassCard>
  );
}

/* =============================================================================================
   Alertas e notificações
   ============================================================================================= */

export function AlertsPanel() {
  const [prefs, setPrefs] = useState<Prefs | null>(null);
  const [texto, setTexto] = useState("");
  const [salvando, setSalvando] = useState(false);

  useEffect(() => {
    let vivo = true;
    void (async () => {
      try {
        const p = await metrics.getPrefs();
        if (!vivo) return;
        setPrefs(p);
        setTexto(p.thresholds.join(", "));
      } catch (e) {
        toast.error("Preferências", { description: errMsg(e) });
      }
    })();
    return () => {
      vivo = false;
    };
  }, []);

  const salvarLimiares = async () => {
    // Aceita "50, 75 90" e "90%": o campo é de texto justamente para dar para digitar a lista.
    const partes = texto
      .split(/[,;\s]+/)
      .map((s) => s.trim().replace(/%$/, ""))
      .filter(Boolean);
    const nums = partes.map((s) => Number.parseInt(s, 10));
    if (!nums.length || nums.some((n) => !Number.isInteger(n) || n < 1 || n > 100)) {
      toast.error("Limiares: use números de 1 a 100 separados por vírgula.");
      return;
    }
    setSalvando(true);
    try {
      const p = await metrics.setThresholds(nums);
      setPrefs(p);
      setTexto(p.thresholds.join(", "));
      toast.success("Limiares de alerta salvos.");
    } catch (e) {
      toast.error("Limiares", { description: errMsg(e) });
    } finally {
      setSalvando(false);
    }
  };

  const alternar = async (campo: "notify_limits" | "notify_done" | "notify_permission", v: boolean) => {
    // Atualiza na hora e corrige com a resposta: o interruptor não pode esperar o IPC para mexer.
    setPrefs((p) => (p ? { ...p, [campo]: v } : p));
    try {
      setPrefs(await metrics.setPrefs({ [campo]: v }));
    } catch (e) {
      toast.error("Notificações", { description: errMsg(e) });
      setPrefs((p) => (p ? { ...p, [campo]: !v } : p));
    }
  };

  return (
    <GlassCard level={2} className="flex min-w-0 flex-col" initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
      <CardHeader icon={Bell} title="Alertas e notificações" subtitle="Avisos de limite e notificações do Windows" />
      <div className="flex min-w-0 flex-col gap-3 px-4 pb-4">
        <Field
          label="Limiares de alerta (% das janelas de 5h e semanais)"
          hint="Cada limiar avisa uma vez por janela. Chegar a 100% sempre avisa, esteja na lista ou não."
        >
          <div className="flex items-center gap-2">
            <TextInput value={texto} onChange={(e) => setTexto(e.target.value)} placeholder="50, 75, 90" />
            <Button variant="secondary" onClick={() => void salvarLimiares()} loading={salvando}>
              Salvar
            </Button>
          </div>
        </Field>

        <div className="flex flex-col gap-2.5 border-t border-line pt-3">
          <Switch
            checked={!!prefs?.notify_limits}
            onChange={(v) => void alternar("notify_limits", v)}
            disabled={!prefs}
            label="Notificar limites de uso"
            description="Quando uma janela cruza um dos limiares acima"
          />
          <Switch
            checked={!!prefs?.notify_done}
            onChange={(v) => void alternar("notify_done", v)}
            disabled={!prefs}
            label="Notificar resposta pronta"
            description="Só quando a janela do Tandem não está em foco"
          />
          <Switch
            checked={!!prefs?.notify_permission}
            onChange={(v) => void alternar("notify_permission", v)}
            disabled={!prefs}
            label="Notificar aprovação pendente"
            description="Só quando a janela do Tandem não está em foco"
          />
        </div>

        <ButtonRow>
          <Button
            variant="subtle"
            icon={BellRing}
            onClick={() => void metrics.testNotification().catch((e) => toast.error("Notificação", { description: errMsg(e) }))}
          >
            Testar notificação
          </Button>
        </ButtonRow>
      </div>
    </GlassCard>
  );
}
