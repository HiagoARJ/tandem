/**
 * Preferências de LEIAUTE da casca, por máquina: painel de git e barra de conversas recolhidos,
 * grupos da barra de conversas abertos. Ficam no `localStorage` (é conveniência, não dado): se o armazenamento falhar, o app
 * abre no padrão e segue funcionando.
 *
 * Não confundir com `stores/theme.ts`, que é preferência visual e vai para o `config.toml`.
 */

import { create } from "zustand";

const CHAVE = "tandem.ui.v1";

interface Salvo {
  /** Barra de conversas (à direita) recolhida. */
  sidebarHidden: boolean;
  /** Painel de git (à esquerda) recolhido. */
  scmHidden: boolean;
  /** Grupos recolhíveis da barra lateral que o usuário ABRIU (`<conta>:<grupo>`). */
  openGroups: string[];
}

function ler(): Salvo {
  try {
    const v = JSON.parse(localStorage.getItem(CHAVE) ?? "{}") as Partial<Salvo>;
    return { sidebarHidden: !!v.sidebarHidden, scmHidden: !!v.scmHidden, openGroups: Array.isArray(v.openGroups) ? v.openGroups : [] };
  } catch {
    return { sidebarHidden: false, scmHidden: false, openGroups: [] };
  }
}

function gravar(s: Salvo): void {
  try {
    localStorage.setItem(CHAVE, JSON.stringify(s));
  } catch {
    /* sem armazenamento (perfil novo, modo privado): só não lembra na próxima abertura */
  }
}

interface UiState extends Salvo {
  toggleSidebar: () => void;
  setSidebarHidden: (v: boolean) => void;
  toggleScm: () => void;
  toggleGroup: (key: string) => void;
  isGroupOpen: (key: string) => boolean;
}

export const useUi = create<UiState>((set, get) => ({
  ...ler(),
  toggleSidebar: () => get().setSidebarHidden(!get().sidebarHidden),
  setSidebarHidden: (v) => {
    set({ sidebarHidden: v });
    gravar({ sidebarHidden: v, scmHidden: get().scmHidden, openGroups: get().openGroups });
  },
  toggleScm: () => {
    const scmHidden = !get().scmHidden;
    set({ scmHidden });
    gravar({ sidebarHidden: get().sidebarHidden, scmHidden, openGroups: get().openGroups });
  },
  toggleGroup: (key) => {
    const atual = get().openGroups;
    const openGroups = atual.includes(key) ? atual.filter((k) => k !== key) : [...atual, key];
    set({ openGroups });
    gravar({ sidebarHidden: get().sidebarHidden, scmHidden: get().scmHidden, openGroups });
  },
  isGroupOpen: (key) => get().openGroups.includes(key),
}));
