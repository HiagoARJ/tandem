/**
 * Preferências de LEIAUTE da casca, por máquina: barra lateral recolhida, grupos da barra lateral
 * abertos. Ficam no `localStorage` (é conveniência, não dado): se o armazenamento falhar, o app
 * abre no padrão e segue funcionando.
 *
 * Não confundir com `stores/theme.ts`, que é preferência visual e vai para o `config.toml`.
 */

import { create } from "zustand";

const CHAVE = "relay.ui.v1";

interface Salvo {
  sidebarHidden: boolean;
  /** Grupos recolhíveis da barra lateral que o usuário ABRIU (`<conta>:<grupo>`). */
  openGroups: string[];
}

function ler(): Salvo {
  try {
    const v = JSON.parse(localStorage.getItem(CHAVE) ?? "{}") as Partial<Salvo>;
    return { sidebarHidden: !!v.sidebarHidden, openGroups: Array.isArray(v.openGroups) ? v.openGroups : [] };
  } catch {
    return { sidebarHidden: false, openGroups: [] };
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
  toggleGroup: (key: string) => void;
  isGroupOpen: (key: string) => boolean;
}

export const useUi = create<UiState>((set, get) => ({
  ...ler(),
  toggleSidebar: () => get().setSidebarHidden(!get().sidebarHidden),
  setSidebarHidden: (v) => {
    set({ sidebarHidden: v });
    gravar({ sidebarHidden: v, openGroups: get().openGroups });
  },
  toggleGroup: (key) => {
    const atual = get().openGroups;
    const openGroups = atual.includes(key) ? atual.filter((k) => k !== key) : [...atual, key];
    set({ openGroups });
    gravar({ sidebarHidden: get().sidebarHidden, openGroups });
  },
  isGroupOpen: (key) => get().openGroups.includes(key),
}));
