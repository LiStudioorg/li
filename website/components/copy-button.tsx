"use client";

import { useState } from "react";

interface Props {
  text: string;
  label: string;
  copiedLabel: string;
  className?: string;
}

export default function CopyButton({
  text,
  label,
  copiedLabel,
  className = "",
}: Props) {
  const [copied, setCopied] = useState(false);

  async function handleCopy() {
    try {
      if (navigator.clipboard && window.isSecureContext) {
        await navigator.clipboard.writeText(text);
      } else {
        const area = document.createElement("textarea");
        area.value = text;
        area.style.position = "fixed";
        area.style.opacity = "0";
        document.body.appendChild(area);
        area.select();
        document.execCommand("copy");
        area.remove();
      }
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      setCopied(false);
    }
  }

  return (
    <button
      type="button"
      className={`copy-button ${copied ? "is-copied" : ""} ${className}`.trim()}
      onClick={handleCopy}
      aria-label={label}
    >
      {copied ? copiedLabel : label}
    </button>
  );
}
