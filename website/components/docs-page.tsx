import Link from "next/link";
import { docs, type DocBlock } from "../lib/docs";
import type { Lang } from "../lib/content";
import { localizePath } from "../lib/paths";
import CopyButton from "./copy-button";
import Footer from "./footer";
import Header from "./header";
import LangSync from "./lang-sync";

function renderInline(text: string) {
  const parts = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
  return parts.map((part, i) => {
    if (part.startsWith("**") && part.endsWith("**")) {
      return <strong key={i}>{part.slice(2, -2)}</strong>;
    }
    if (part.startsWith("`") && part.endsWith("`")) {
      return (
        <code className="inline-code" key={i}>
          {part.slice(1, -1)}
        </code>
      );
    }
    return <span key={i}>{part}</span>;
  });
}

function DocCode({
  code,
  title,
  copyLabel,
  copiedLabel,
}: {
  code: string;
  title?: string;
  copyLabel: string;
  copiedLabel: string;
}) {
  return (
    <div className="doc-code">
      <div className="doc-code-bar">
        <span className="window-dots" aria-hidden="true">
          <i />
          <i />
          <i />
        </span>
        <span className="doc-code-title">{title ?? "li"}</span>
        <CopyButton text={code} label={copyLabel} copiedLabel={copiedLabel} />
      </div>
      <pre>
        <code>{code}</code>
      </pre>
    </div>
  );
}

function Block({
  block,
  copyLabel,
  copiedLabel,
}: {
  block: DocBlock;
  copyLabel: string;
  copiedLabel: string;
}) {
  switch (block.type) {
    case "p":
      return <p className="doc-p">{renderInline(block.text)}</p>;
    case "h3":
      return <h3 className="doc-h3">{block.text}</h3>;
    case "code":
      return (
        <DocCode
          code={block.code}
          title={block.title}
          copyLabel={copyLabel}
          copiedLabel={copiedLabel}
        />
      );
    case "list":
      if (block.ordered) {
        return (
          <ol className="doc-list is-ordered">
            {block.items.map((item, i) => (
              <li key={i}>{renderInline(item)}</li>
            ))}
          </ol>
        );
      }
      return (
        <ul className="doc-list">
          {block.items.map((item, i) => (
            <li key={i}>{renderInline(item)}</li>
          ))}
        </ul>
      );
    case "table":
      return (
        <div className="table-wrap">
          <table className="doc-table">
            <thead>
              <tr>
                {block.headers.map((h) => (
                  <th key={h}>{h}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {block.rows.map((row, i) => (
                <tr key={i}>
                  {row.map((cell, j) => (
                    <td key={j}>{renderInline(cell)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case "callout":
      return (
        <aside className={`callout tone-${block.tone ?? "info"}`}>
          <span className="callout-icon" aria-hidden="true">
            {block.tone === "warn" ? "!" : block.tone === "success" ? "✓" : "i"}
          </span>
          <div>
            <strong>{block.title}</strong>
            <p>{renderInline(block.text)}</p>
          </div>
        </aside>
      );
    case "links":
      return (
        <div className="doc-links">
          {block.items.map((item) =>
            item.external ? (
              <a
                key={item.label}
                href={item.href}
                target="_blank"
                rel="noreferrer"
                className="doc-link-btn"
              >
                {item.label}
                <span aria-hidden="true">↗</span>
              </a>
            ) : (
              <Link key={item.label} href={item.href} className="doc-link-btn">
                {item.label}
                <span aria-hidden="true">→</span>
              </Link>
            ),
          )}
        </div>
      );
    case "steps":
      return (
        <ol className="doc-steps">
          {block.items.map((item, i) => (
            <li key={item.title}>
              <div className="doc-step-head">
                <span className="doc-step-num">{String(i + 1).padStart(2, "0")}</span>
                <h3>{item.title}</h3>
              </div>
              <p>{renderInline(item.body)}</p>
              {item.code ? (
                <DocCode code={item.code} copyLabel={copyLabel} copiedLabel={copiedLabel} />
              ) : null}
            </li>
          ))}
        </ol>
      );
    default:
      return null;
  }
}

export default function DocsPage({ lang }: { lang: Lang }) {
  const data = docs[lang];
  const copy = data.copy;
  const homeHref = localizePath("/", lang);

  return (
    <>
      <LangSync lang={lang === "zh" ? "zh-CN" : "en"} />
      <Header lang={lang} page="docs" />
      <main className="docs-main">
        <section className="docs-hero">
          <div className="hero-grid-bg" aria-hidden="true" />
          <div className="container">
            <div className="eyebrow-badge">
              <span className="pulse-dot" aria-hidden="true" />
              {copy.badge}
            </div>
            <h1>{copy.title}</h1>
            <p>{copy.description}</p>
            <span className="docs-updated">{copy.updated}</span>
          </div>
        </section>

        <div className="container docs-layout">
          <aside className="docs-sidebar">
            <div className="toc-card">
              <span className="eyebrow">{copy.tocTitle}</span>
              <nav aria-label={copy.tocTitle}>
                {data.sections.map((section) => (
                  <a href={`#${section.id}`} key={section.id}>
                    <span>{section.number}</span>
                    {section.title}
                  </a>
                ))}
              </nav>
            </div>
            <Link href={homeHref} className="docs-back">
              <span aria-hidden="true">←</span> {copy.backHome}
            </Link>
          </aside>

          <div className="docs-content">
            {data.sections.map((section, index) => (
              <section className="doc-section" id={section.id} key={section.id}>
                <div className="doc-section-head">
                  <span className="doc-section-num">{section.number}</span>
                  <div>
                    <h2>{section.title}</h2>
                    <p className="doc-summary">{section.summary}</p>
                  </div>
                </div>
                <div className="doc-body">
                  {section.blocks.map((block, i) => (
                    <Block
                      key={`${section.id}-${i}`}
                      block={block}
                      copyLabel={copy.copyLabel}
                      copiedLabel={copy.copiedLabel}
                    />
                  ))}
                </div>
                {index < data.sections.length - 1 ? (
                  <div className="doc-next">
                    <span>{copy.nextLabel}</span>
                    <a href={`#${data.sections[index + 1].id}`}>
                      {data.sections[index + 1].title} <span aria-hidden="true">↓</span>
                    </a>
                  </div>
                ) : null}
              </section>
            ))}
            <div className="docs-end">
              <Link href={homeHref} className="btn btn-ghost">
                <span aria-hidden="true">←</span> {copy.backHome}
              </Link>
            </div>
          </div>
        </div>
      </main>
      <Footer lang={lang} />
    </>
  );
}
