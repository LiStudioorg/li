import type { Lang } from "./content";

export function localizePath(path: string, lang: Lang): string {
  if (!path.startsWith("/")) return path;
  if (lang === "en") return path;
  if (path === "/") return "/zh/";
  if (path.startsWith("/zh")) return path;
  return `/zh${path}`;
}

export function alternatePagePath(page: "home" | "docs", lang: Lang): string {
  if (page === "docs") return lang === "en" ? "/zh/docs/" : "/docs/";
  return lang === "en" ? "/zh/" : "/";
}
