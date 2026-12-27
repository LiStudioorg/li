import Link from "next/link";
import { content, GITHUB_URL, type Lang } from "../lib/content";
import { localizePath } from "../lib/paths";
import BrandMark from "./brand";

export default function Footer({ lang }: { lang: Lang }) {
  const c = content[lang];
  const homeHref = localizePath("/", lang);
  const docsHref = localizePath("/docs/", lang);

  return (
    <footer className="site-footer">
      <div className="container footer-grid">
        <div className="footer-brand">
          <Link href={homeHref} className="brand" aria-label={c.nav.homeLabel}>
            <BrandMark size={38} />
            <span className="brand-text">
              <span className="brand-name">li</span>
              <span className="brand-sub">language</span>
            </span>
          </Link>
          <p>{c.footer.tagline}</p>
          <span className="footer-badge">MIT OR Apache-2.0</span>
        </div>

        <div className="footer-col">
          <h4>{c.footer.product}</h4>
          <Link href={localizePath("/#language", lang)}>{c.footer.language}</Link>
          <Link href={localizePath("/#toolchain", lang)}>{c.footer.toolchain}</Link>
          <Link href={localizePath("/#roadmap", lang)}>{c.footer.roadmap}</Link>
          <Link href={localizePath("/#quickstart", lang)}>{c.footer.quickstart}</Link>
        </div>

        <div className="footer-col">
          <h4>{c.footer.resources}</h4>
          <Link href={docsHref}>{c.footer.docs}</Link>
          <a
            href="https://github.com/LiStudioorg/li/blob/main/BOOTSTRAP.md"
            target="_blank"
            rel="noreferrer"
          >
            {c.footer.bootstrap}
          </a>
          <a
            href="https://github.com/LiStudioorg/li/blob/main/LICENSE"
            target="_blank"
            rel="noreferrer"
          >
            {c.footer.license}
          </a>
          <a
            href={
              lang === "zh"
                ? "https://github.com/LiStudioorg/li/blob/main/README.zh.md"
                : "https://github.com/LiStudioorg/li/blob/main/README.md"
            }
            target="_blank"
            rel="noreferrer"
          >
            {lang === "zh" ? "README.zh.md" : "README.md"}
          </a>
        </div>

        <div className="footer-col">
          <h4>{c.footer.community}</h4>
          <a href={GITHUB_URL} target="_blank" rel="noreferrer">
            GitHub
          </a>
          <a
            href={`${GITHUB_URL}/issues`}
            target="_blank"
            rel="noreferrer"
          >
            {c.footer.issues}
          </a>
          <a
            href={`${GITHUB_URL}/blob/main/CONTRIBUTING.md`}
            target="_blank"
            rel="noreferrer"
          >
            CONTRIBUTING
          </a>
        </div>
      </div>

      <div className="container footer-bottom">
        <span>© 2026 {c.footer.rights}</span>
        <span className="footer-mono">li --version · 0.3.0-dev</span>
      </div>
    </footer>
  );
}
