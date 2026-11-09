/**
 * Ícone de cada ferramenta do Claude Code.
 *
 * Porte de `tool_icon` em `ui-leptos/src/chat/transcript.rs`, que devolvia um GLIFO (`◧ ✎ ⌕ ◈
 * ⚙`). Trocar por `lucide-react` não é só gosto: o glifo depende de a fonte do Windows ter
 * aquele caractere (num Windows sem a "Segoe UI Symbol" certa, `◧` virava um quadrado vazio),
 * não tem traço consistente entre os símbolos e não escala com o tamanho do texto. O ícone vem
 * em SVG, com o mesmo traço e o tamanho em prop numérica, como o design system exige.
 */

import {
  Bot,
  Brain,
  CircleHelp,
  ClipboardList,
  Download,
  FilePen,
  FilePlus,
  FileSearch,
  FileText,
  Globe,
  ListChecks,
  Plug,
  Search,
  Sparkles,
  Terminal,
  Wrench,
  type LucideIcon,
} from "lucide-react";

const MAPA: Record<string, LucideIcon> = {
  Bash: Terminal,
  BashOutput: Terminal,
  KillShell: Terminal,
  PowerShell: Terminal,
  Read: FileText,
  Edit: FilePen,
  MultiEdit: FilePen,
  NotebookEdit: FilePen,
  Write: FilePlus,
  Grep: Search,
  Glob: FileSearch,
  ToolSearch: FileSearch,
  WebFetch: Download,
  WebSearch: Globe,
  Task: Bot,
  Agent: Bot,
  TodoWrite: ListChecks,
  Skill: Sparkles,
  ExitPlanMode: ClipboardList,
  AskUserQuestion: CircleHelp,
};

/** Ícone da ferramenta `name` (engrenagem quando não conhecemos). */
export function toolIcon(name: string): LucideIcon {
  // Ferramenta de MCP: `mcp__servidor__ferramenta`.
  if (name.startsWith("mcp__")) return Plug;
  return MAPA[name] ?? Wrench;
}

/** Ícone do raciocínio (usado no bloco "Pensando…" e no item de pensamento). */
export const thinkingIcon = Brain;

/** Nome curto para MCP: `mcp__servidor__ferramenta` -> `servidor · ferramenta`. */
export function toolLabel(name: string): string {
  if (!name.startsWith("mcp__")) return name;
  return name.slice(5).replace("__", " · ");
}
