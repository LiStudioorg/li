import type { Metadata } from "next";
import DocsPage from "../../../components/docs-page";

export const metadata: Metadata = {
  title: "官方文档",
  description:
    "安装 li、学习语言、了解编译流水线，并跟进全原生重写。",
  alternates: {
    languages: {
      en: "/docs/",
      "zh-CN": "/zh/docs/",
    },
  },
};

export default function ZhDocsRoute() {
  return <DocsPage lang="zh" />;
}
