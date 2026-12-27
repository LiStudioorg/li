import Link from "next/link";
import { content, GITHUB_URL, type Lang } from "../lib/content";
import { localizePath } from "../lib/paths";
import CodeTabs from "./code-tabs";
import CopyButton from "./copy-button";
import Footer from "./footer";
import Header from "./header";

interface Props {
  lang: Lang;
}

const GITHUB_README = {
  en: "https://github.com/LiStudioorg/li/blob/main/README.md",
  zh: "https://github.com/LiStudioorg/li/blob/main/README.zh.md",
};

export default function Site({ lang }: Props) {
  const c = content[lang];
  const docsHref = localizePath("/docs/", lang);
  const quickHref = localizePath("/#quickstart", lang);
  const uiCopy = lang === "zh" ? { copy: "复制", copied: "已复制" } : { copy: "Copy", copied: "Copied" };

  return (
    <>
      <Header lang={lang} page="home" />

      <main className="home-main" id="top">
        <section className="hero" aria-labelledby="hero-title">
          <div className="hero-grid-bg" aria-hidden="true" />
          <div className="hero-glow hero-glow-a" aria-hidden="true" />
          <div className="hero-glow hero-glow-b" aria-hidden="true" />

          <div className="container hero-inner">
            <div className="hero-copy">
              <div className="eyebrow-badge">
                <span className="pulse-dot" aria-hidden="true" />
                {c.hero.badge}
              </div>
              <h1 id="hero-title" className="hero-title">
                <span>{c.hero.titleTop}</span>
                <em>{c.hero.titleAccent}</em>
              </h1>
              <p className="hero-desc">{c.hero.description}</p>
              <div className="hero-actions">
                <Link href={quickHref} className="btn btn-primary">
                  {c.hero.primary}
                  <span aria-hidden="true">→</span>
                </Link>
                <Link href={docsHref} className="btn btn-ghost">
                  {c.hero.secondary}
                </Link>
              </div>
              <p className="hero-note">{c.hero.note}</p>
              <div className="hero-chips">
                {c.hero.chips.map((chip) => (
                  <span className="chip" key={chip}>
                    {chip}
                  </span>
                ))}
              </div>
            </div>

            <div className="hero-visual" aria-label="li terminal preview">
              <div className="editor-window">
                <div className="window-bar">
                  <span className="window-dots" aria-hidden="true">
                    <i />
                    <i />
                    <i />
                  </span>
                  <span className="window-file">hello.li</span>
                  <span className="window-tag">{c.hero.statusTitle}</span>
                </div>
                <div className="hero-code">
                  <div className="code-line">
                    <span className="line-no">01</span>
                    <span className="line-code">
                      <span className="tok-keyword">fn</span>{" "}
                      <span className="tok-builtin">main</span>() {"{"}
                    </span>
                  </div>
                  <div className="code-line">
                    <span className="line-no">02</span>
                    <span className="line-code">
                      {"    "}
                      <span className="tok-builtin">__println</span>(
                      <span className="tok-string">&quot;你好，li 语言！&quot;</span>);
                    </span>
                  </div>
                  <div className="code-line">
                    <span className="line-no">03</span>
                    <span className="line-code">{"}"}</span>
                  </div>
                </div>
                <div className="hero-terminal">
                  {c.hero.terminal.map((line, i) => (
                    <div className={`terminal-line kind-${line.kind ?? "out"}`} key={i}>
                      {line.prompt ? <span className="prompt">{line.prompt}</span> : null}
                      <span>{line.text}</span>
                    </div>
                  ))}
                </div>
                <div className="pipeline-status">
                  <span className="status-label">{c.hero.statusTitle}</span>
                  <div className="status-flow">
                    {c.hero.statusItems.map((item, i) => (
                      <span className="status-item" key={item}>
                        {item}
                        {i < c.hero.statusItems.length - 1 ? (
                          <span className="status-arrow" aria-hidden="true">
                            →
                          </span>
                        ) : null}
                      </span>
                    ))}
                  </div>
                </div>
              </div>
              <div className="floating-chip chip-a">x86_64 · ELF64</div>
              <div className="floating-chip chip-b">aarch64 · Mach-O</div>
            </div>
          </div>
        </section>

        <section className="stats-strip" aria-label="li facts">
          <div className="container stats-grid">
            {c.stats.map((stat) => (
              <div className="stat-item" key={stat.label}>
                <span className="stat-value">{stat.value}</span>
                <span className="stat-label">{stat.label}</span>
              </div>
            ))}
          </div>
        </section>

        <section className="section pipeline-section" id="toolchain">
          <div className="container">
            <div className="section-head">
              <span className="eyebrow">{c.pipeline.eyebrow}</span>
              <h2>{c.pipeline.title}</h2>
              <p>{c.pipeline.description}</p>
            </div>
            <ol className="pipeline-flow">
              {c.pipeline.steps.map((step, i) => (
                <li className="pipeline-node" key={step.name}>
                  <span className="node-index">{String(i + 1).padStart(2, "0")}</span>
                  <strong>{step.name}</strong>
                  <span>{step.detail}</span>
                  {i < c.pipeline.steps.length - 1 ? (
                    <span className="node-arrow" aria-hidden="true">
                      →
                    </span>
                  ) : null}
                </li>
              ))}
            </ol>
            <p className="pipeline-note">{c.pipeline.note}</p>
          </div>
        </section>

        <section className="section features-section" id="language">
          <div className="container">
            <div className="section-head">
              <span className="eyebrow">{c.features.eyebrow}</span>
              <h2>{c.features.title}</h2>
              <p>{c.features.description}</p>
            </div>
            <div className="features-grid">
              {c.features.items.map((item, i) => (
                <article
                  className={`feature-card ${i === 0 ? "is-featured" : ""}`.trim()}
                  key={item.index}
                >
                  <div className="feature-top">
                    <span className="feature-index">{item.index}</span>
                    <span className="feature-mark" aria-hidden="true">
                      ↗
                    </span>
                  </div>
                  <h3>{item.title}</h3>
                  <p>{item.body}</p>
                </article>
              ))}
            </div>
          </div>
        </section>

        <section className="section code-section" id="code">
          <div className="container">
            <div className="section-head">
              <span className="eyebrow">{c.code.eyebrow}</span>
              <h2>{c.code.title}</h2>
              <p>{c.code.description}</p>
            </div>
            <CodeTabs
              labels={c.code.tabLabels}
              notes={c.code.notes}
              runLabel={c.code.runLabel}
              outputLabel={c.code.outputLabel}
              copyLabel={uiCopy.copy}
              copiedLabel={uiCopy.copied}
            />
          </div>
        </section>

        <section className="section docs-teaser" id="docs">
          <div className="container">
            <div className="section-head split-head">
              <div>
                <span className="eyebrow">{c.docsTeaser.eyebrow}</span>
                <h2>{c.docsTeaser.title}</h2>
              </div>
              <p>{c.docsTeaser.description}</p>
            </div>
            <div className="docs-grid">
              {c.docsTeaser.cards.map((card) => (
                <Link
                  className="doc-card"
                  href={localizePath(card.href, lang)}
                  key={card.title}
                >
                  <span className="doc-card-tag">{card.tag}</span>
                  <h3>{card.title}</h3>
                  <p>{card.body}</p>
                  <span className="doc-card-link" aria-hidden="true">
                    →
                  </span>
                </Link>
              ))}
            </div>
            <div className="docs-cta">
              <Link href={docsHref} className="btn btn-primary">
                {c.docsTeaser.cta}
                <span aria-hidden="true">→</span>
              </Link>
            </div>
          </div>
        </section>

        <section className="section roadmap-section" id="roadmap">
          <div className="container">
            <div className="section-head">
              <span className="eyebrow">{c.roadmap.eyebrow}</span>
              <h2>{c.roadmap.title}</h2>
              <p>{c.roadmap.description}</p>
            </div>
            <div className="milestones">
              {c.roadmap.milestones.map((m) => (
                <article
                  className={`milestone-card state-${m.state}`}
                  key={m.phase}
                >
                  <div className="milestone-head">
                    <span className="milestone-phase">{m.phase}</span>
                    <span className={`status-pill state-${m.state}`}>{m.status}</span>
                  </div>
                  <h3>{m.title}</h3>
                  <ul>
                    {m.points.map((point) => (
                      <li key={point}>{point}</li>
                    ))}
                  </ul>
                </article>
              ))}
            </div>
            <div className="targets-panel">
              <div className="targets-head">
                <h3>{c.roadmap.targetsTitle}</h3>
                <p>{c.roadmap.targetNote}</p>
              </div>
              <div className="targets-grid">
                {c.roadmap.targets.map((t) => (
                  <div className="target-item" key={t.label}>
                    <strong>{t.value}</strong>
                    <span>{t.label}</span>
                    <em>{t.status}</em>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </section>

        <section className="section quickstart-section" id="quickstart">
          <div className="container">
            <div className="section-head">
              <span className="eyebrow">{c.quickstart.eyebrow}</span>
              <h2>{c.quickstart.title}</h2>
              <p>{c.quickstart.description}</p>
            </div>
            <div className="quickstart-grid">
              {c.quickstart.steps.map((step, i) => (
                <article className="quick-step" key={step.title}>
                  <div className="quick-step-head">
                    <span className="step-number">0{i + 1}</span>
                    <h3>{step.title}</h3>
                  </div>
                  <p>{step.body}</p>
                  <div className="mini-terminal">
                    <div className="mini-terminal-bar">
                      <span className="window-dots" aria-hidden="true">
                        <i />
                        <i />
                        <i />
                      </span>
                      <span>terminal</span>
                      <CopyButton
                        text={step.code}
                        label={uiCopy.copy}
                        copiedLabel={uiCopy.copied}
                      />
                    </div>
                    <pre>
                      <code>{step.code}</code>
                    </pre>
                  </div>
                </article>
              ))}
            </div>
            <div className="quickstart-footer">
              <p>{c.quickstart.note}</p>
              <div className="hero-actions">
                <a
                  className="btn btn-ghost"
                  href={GITHUB_README[lang]}
                  target="_blank"
                  rel="noreferrer"
                >
                  {c.quickstart.readme}
                </a>
                <a
                  className="btn btn-ghost"
                  href={`${GITHUB_URL}/blob/main/BOOTSTRAP.md`}
                  target="_blank"
                  rel="noreferrer"
                >
                  {c.quickstart.bootstrap}
                </a>
              </div>
            </div>
          </div>
        </section>
      </main>

      <Footer lang={lang} />
    </>
  );
}
