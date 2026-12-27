import type { Metadata } from "next";
import DocsPage from "../../components/docs-page";

export const metadata: Metadata = {
  title: "Documentation",
  description:
    "Install li, learn the language, inspect the compiler pipeline and follow the pure-native toolchain.",
  alternates: {
    languages: {
      en: "/docs/",
      "zh-CN": "/zh/docs/",
    },
  },
};

export default function DocsRoute() {
  return <DocsPage lang="en" />;
}
