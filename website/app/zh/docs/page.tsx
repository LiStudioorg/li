import type { Metadata } from "next";
import DocsPage from "../../../components/docs-page";

export const metadata: Metadata = {
  title: "官方文档",
  description:
    "安装 li、学习语言、了解编译流水线，并了解纯原生工具链。",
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
