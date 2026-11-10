/**
 * Mapa de agentes numa ABA PRÓPRIA do app, para ver ao lado de outra coisa.
 *
 * É o mesmo [`AgentMap`] que a aba de chat mostra na sua segunda "aba" (Conversa | Agentes). A
 * diferença é de onde vem o estado ao vivo: aqui não há contexto da conversa, então ele vem do
 * registro de lojas (`ui/src/chat/registry.ts`) pelo id da aba de chat que abriu este mapa. Se
 * aquela aba fechou, o mapa continua funcionando só com o disco.
 */

import { ArrowLeft } from "lucide-react";
import type { ChatTarget } from "../lib/types";
import { useApp } from "../stores/app";
import { Page } from "../components/Glass";
import { Button } from "../components/Button";
import { useLojaDaAba } from "../chat/registry";
import { AgentMap } from "./AgentMap";

export interface AgentsPageProps {
  /** A conversa cujo mapa se mostra. `session` vem sempre preenchida. */
  target: ChatTarget;
  /** Id da aba de chat de onde o mapa foi aberto, para ler o estado ao vivo dela. */
  chatTab?: number;
}

export function AgentsPage({ target, chatTab }: AgentsPageProps) {
  const store = useLojaDaAba(chatTab);
  const setActive = useApp((s) => s.setActive);
  // A aba de chat de origem ainda existe? Só então vale o "voltar".
  const abaExiste = useApp((s) => chatTab != null && s.tabs.some((t) => t.id === chatTab));

  return (
    <Page maxWidth={1100}>
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <div className="min-w-0 flex-1">
          <h2 className="ellipsis text-xl font-semibold text-fg">{target.session?.title ?? "Conversa"}</h2>
          <p className="text-sm text-muted">
            {store ? "Ao vivo, ligado à aba da conversa." : "Lido do disco — abra a conversa para acompanhar ao vivo."}
          </p>
        </div>
        {abaExiste && (
          <Button variant="secondary" size="sm" icon={ArrowLeft} onClick={() => setActive(chatTab!)}>
            Voltar à conversa
          </Button>
        )}
      </div>
      <AgentMap store={store} sessionPath={target.session?.path ?? null} account={target.account} />
    </Page>
  );
}
