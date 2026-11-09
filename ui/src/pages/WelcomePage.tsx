/**
 * Tela inicial (nenhuma aba aberta): cartões das contas com 5h/semanal e os dois atalhos.
 * Porte de `Welcome` em `ui-leptos/src/app.rs`.
 */

import { motion } from "motion/react";
import { FolderPlus, PieChart, Users } from "lucide-react";
import { useState } from "react";
import { staggerCards, viewVariants } from "../lib/motion";
import { identityLabel } from "../lib/types";
import { useApp } from "../stores/app";
import { Badge, Dot } from "../components/Badge";
import { Button } from "../components/Button";
import { EmptyState, GlassCard } from "../components/Glass";
import { MiniLimits } from "../components/Meter";
import { OpenFolderDialog, PickFolderButton } from "../shell/dialogs";
import type { PickedFolder } from "../lib/types";

export function WelcomePage() {
  const accounts = useApp((s) => s.accounts);
  const open = useApp((s) => s.open);
  const [picked, setPicked] = useState<PickedFolder | null>(null);

  return (
    <motion.div
      variants={viewVariants}
      initial="initial"
      animate="animate"
      className="flex h-full flex-col items-center justify-center gap-3 overflow-auto px-8 py-10 text-center"
    >
      {/* Placa de vidro: este texto fica direto sobre o Mica, e o Mica é o papel de parede do
          usuário. Sem a placa, num papel de parede claro o contraste cai para 1,1:1. */}
      <GlassCard level={2} lustre className="flex flex-col items-center gap-1.5 px-9 py-6">
        <h1 className="text-3xl font-bold tracking-tight text-fg">Relay</h1>
        <p className="max-w-lg text-base text-fg-2">Escolha uma conversa na barra lateral ou comece uma nova em um projeto.</p>
      </GlassCard>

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
        <div className="my-3 flex flex-wrap justify-center gap-3">
          {accounts.map((a, i) => (
            <GlassCard
              key={a.id}
              level={2}
              lustre
              accent={a.color}
              className="flex min-w-[250px] flex-col gap-2 p-4 text-left"
              initial={{ opacity: 0, y: 12 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ delay: staggerCards(i) }}
            >
              <div className="flex items-center gap-2">
                <Dot color={a.color} size={10} />
                <strong className="text-base font-semibold text-fg">{a.name}</strong>
                {a.is_default && <Badge tone="acc">padrão</Badge>}
              </div>
              <div className="ellipsis text-xs text-muted">{identityLabel(a)}</div>
              <MiniLimits limits={a.limits} />
            </GlassCard>
          ))}
        </div>
      )}

      <div className="flex flex-wrap items-center justify-center gap-2">
        <div className="w-[170px]">
          <PickFolderButton onPicked={setPicked} label="Abrir pasta" />
        </div>
        <Button variant="secondary" icon={Users} onClick={() => open({ kind: "accounts" })}>
          Gerenciar contas
        </Button>
        <Button variant="ghost" icon={PieChart} onClick={() => open({ kind: "usage" })}>
          Ver consumo
        </Button>
      </div>
      {accounts.length > 0 && (
        <p className="veil flex items-center gap-1.5 px-3 py-1.5 text-xs text-muted">
          <FolderPlus size={12} />
          “Abrir pasta” fixa uma pasta na barra lateral, mesmo sem histórico.
        </p>
      )}

      <OpenFolderDialog picked={picked} onClose={() => setPicked(null)} />
    </motion.div>
  );
}
