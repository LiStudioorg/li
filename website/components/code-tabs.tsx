"use client";

import { useState } from "react";
import { codeSamples } from "../lib/content";
import CopyButton from "./copy-button";

interface Props {
  labels: string[];
  notes: string[];
  runLabel: string;
  outputLabel: string;
  copyLabel: string;
  copiedLabel: string;
}

const KEYWORDS = new Set([
  "fn",
  "let",
  "mut",
  "return",
  "while",
  "if",
  "else",
  "struct",
  "impl",
  "enum",
  "match",
  "use",
  "pub",
  "const",
  "true",
  "false",
  "for",
  "in",
  "loop",
  "break",
  "continue",
  "unsafe",
]);

const TYPES = new Set(["i64", "f64", "bool", "str", "Unit"]);

const TOKEN_RE =
  /(\/\/.*$)|("(?:\\.|[^"\\])*")|([A-Za-z_][A-Za-z0-9_]*)|(\d+(?:\.\d+)?)|([{}()\[\];,.:=+\-<>*&!]+)|(\s+)/g;

function classify(token: string, matched: string): string | null {
  if (matched.startsWith("//")) return "tok-comment";
  if (matched.startsWith('"')) return "tok-string";
  if (KEYWORDS.has(token)) return "tok-keyword";
  if (TYPES.has(token)) return "tok-type";
  if (/^\d/.test(token)) return "tok-number";
  if (/^[A-Z]/.test(token)) return "tok-type-name";
  if (/^[{}()\[\];,.:=+\-<>*&!]+$/.test(token)) return "tok-punct";
  if (token === "__println" || token === "__println_i64") return "tok-builtin";
  return null;
}

function highlightLine(line: string) {
  const nodes: React.ReactNode[] = [];
  let cursor = 0;
  let key = 0;
  TOKEN_RE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = TOKEN_RE.exec(line)) !== null) {
    if (match.index > cursor) {
      nodes.push(<span key={key++}>{line.slice(cursor, match.index)}</span>);
    }
    const token = match[0];
    const cls = classify(token, token);
    nodes.push(
      cls ? (
        <span key={key++} className={cls}>
          {token}
        </span>
      ) : (
        <span key={key++}>{token}</span>
      ),
    );
    cursor = match.index + token.length;
  }
  if (cursor < line.length) {
    nodes.push(<span key={key++}>{line.slice(cursor)}</span>);
  }
  return nodes;
}

export default function CodeTabs({
  labels,
  notes,
  runLabel,
  outputLabel,
  copyLabel,
  copiedLabel,
}: Props) {
  const [active, setActive] = useState(0);
  const sample = codeSamples[active];
  const lines = sample.code.split("\n");

  return (
    <div className="code-showcase">
      <div className="code-tabs" role="tablist" aria-label="Code examples">
        {labels.map((label, i) => (
          <button
            key={label}
            type="button"
            role="tab"
            aria-selected={active === i}
            className={`code-tab ${active === i ? "is-active" : ""}`.trim()}
            onClick={() => setActive(i)}
          >
            <span className="tab-index">0{i + 1}</span>
            {label}
          </button>
        ))}
      </div>

      <div className="code-panel" role="tabpanel">
        <div className="code-window">
          <div className="window-bar">
            <span className="window-dots" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
            <span className="window-file">{sample.filename}</span>
            <CopyButton
              text={sample.code}
              label={copyLabel}
              copiedLabel={copiedLabel}
            />
          </div>
          <pre className="code-pre">
            <code>
              {lines.map((line, i) => (
                <span className="code-line" key={`${active}-${i}`}>
                  <span className="line-no">{String(i + 1).padStart(2, "0")}</span>
                  <span className="line-code">
                    {line.length ? highlightLine(line) : " "}
                  </span>
                </span>
              ))}
            </code>
          </pre>
        </div>

        <aside className="code-side">
          <p className="code-note">{notes[active]}</p>
          <div className="run-panel">
            <span className="run-label">{runLabel}</span>
            <div className="run-line">
              <span className="prompt">$</span> li run {sample.filename}
            </div>
            <span className="run-label">{outputLabel}</span>
            <div className="run-output">{sample.output}</div>
          </div>
        </aside>
      </div>
    </div>
  );
}
