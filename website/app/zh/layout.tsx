import type { Metadata } from "next";
import LangSync from "../../components/lang-sync";

export const metadata: Metadata = {
  title: {
    default: "li — 从第一性原理写起的系统语言",
    template: "%s · li",
  },
  description:
    "li 是一门静态类型、编译型系统语言，拥有全链路自研前端、优化器、原生后端、汇编器、对象文件与链接器。",
};

export default function ZhLayout({
  children,
}: Readonly<{ children: React.ReactNode }>) {
  return (
    <div lang="zh-CN">
      <LangSync lang="zh-CN" />
      {children}
    </div>
  );
}
