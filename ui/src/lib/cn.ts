export type ClassValue = string | false | null | undefined | 0;

/** Junta classes, descartando as falsas. `cn("a", cond && "b")`. */
export function cn(...classes: ClassValue[]): string {
  return classes.filter(Boolean).join(" ");
}
