import type { Metadata, Viewport } from "next";
import "./globals.css";

export const metadata: Metadata = {
  metadataBase: new URL("https://listudioorg.github.io/li/"),
  title: {
    default: "li — Systems programming from first principles",
    template: "%s · li",
  },
  description:
    "li is a statically typed, compiled systems language with its own frontend, optimizer, native backends, assembler, object files and linker.",
  applicationName: "li",
  keywords: [
    "li language",
    "systems programming",
    "compiler",
    "self-hosting",
    "native",
    "x86-64",
    "AArch64",
    "ELF64",
    "Mach-O",
  ],
  authors: [{ name: "LiStudioorg", url: "https://github.com/LiStudioorg" }],
  openGraph: {
    title: "li — Systems programming from first principles",
    description:
      "A statically typed, compiled systems language with a fully self-developed toolchain. No LLVM. No third-party compiler libraries.",
    url: "https://listudioorg.github.io/li/",
    siteName: "li language",
    type: "website",
  },
  twitter: {
    card: "summary",
    title: "li — Systems programming from first principles",
    description:
      "A statically typed, compiled systems language with a fully self-developed toolchain.",
  },
};

export const viewport: Viewport = {
  width: "device-width",
  initialScale: 1,
  themeColor: "#080b0e",
};

export default function RootLayout({
  children,
}: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="en">
      <body>{children}</body>
    </html>
  );
}
