import Link from "next/link";
import { content, GITHUB_URL, type Lang } from "../lib/content";
import { alternatePagePath, localizePath } from "../lib/paths";
import BrandMark from "./brand";

interface Props {
  lang: Lang;
  page: "home" | "docs";
}

export default function Header({ lang, page }: Props) {
  const c = content[lang];
  const other: Lang = lang === "en" ? "zh" : "en";
  const homeHref = localizePath("/", lang);
  const docsHref = localizePath("/docs/", lang);
  const sectionHref = (id: string) =>
    localizePath(page === "home" ? `/#${id}` : `/#${id}`, lang);

  return (
    <header className="site-header">
      <div className="container header-inner">
        <Link href={homeHref} className="brand" aria-label={c.nav.homeLabel}>
          <BrandMark />
          <span className="brand-text">
            <span className="brand-name">li</span>
            <span className="brand-sub">language</span>
          </span>
        </Link>

        <nav className="main-nav" aria-label="Primary">
          <Link href={sectionHref("language")} className="nav-link">
            {c.nav.language}
          </Link>
          <Link href={sectionHref("toolchain")} className="nav-link">
            {c.nav.toolchain}
          </Link>
          <Link href={sectionHref("roadmap")} className="nav-link">
            {c.nav.roadmap}
          </Link>
          <Link
            href={docsHref}
            className={`nav-link ${page === "docs" ? "is-active" : ""}`.trim()}
          >
            {c.nav.docs}
          </Link>
        </nav>

        <div className="header-actions">
          <div className="lang-switch" aria-label="Language">
            {lang === "en" ? (
              <>
                <span className="lang-active">EN</span>
                <Link href={alternatePagePath(page, lang)} className="lang-link">
                  中文
                </Link>
              </>
            ) : (
              <>
                <Link href={alternatePagePath(page, lang)} className="lang-link">
                  EN
                </Link>
                <span className="lang-active">中文</span>
              </>
            )}
          </div>
          <a
            href={GITHUB_URL}
            className="github-link"
            target="_blank"
            rel="noreferrer"
          >
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
              <path
                fill="currentColor"
                d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.65 7.65 0 0 1 4.01 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z"
              />
            </svg>
            <span>{c.nav.github}</span>
          </a>
        </div>
      </div>
    </header>
  );
}
