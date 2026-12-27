# li Official Website

**English** | [简体中文](README.zh.md)

The official website for the **li** language, built with **Next.js 16 (App Router)** and statically exported for GitHub Pages.

## Repository and mirrors

- **Primary repository (source of truth):** <https://github.com/LiStudioorg/li>
- **Backup mirrors:** <https://gitea.com/LiStudioorg/li> · <https://codeberg.org/LiStudioorg/li>

## Routes

| Route | Language | Content |
|---|---|---|
| `/` | English | Landing page |
| `/zh/` | 简体中文 | 中文首页 |
| `/docs/` | English | Full documentation (8 sections) |
| `/zh/docs/` | 简体中文 | 完整中文文档（8 个章节） |

Every page has a language switch in the header; the default language is English. Documentation includes overview, quick start, language tour, toolchain architecture, native backends & targets, bootstrap & recovery, roadmap & performance goals, and CLI reference.

## Local development

```bash
cd website
npm ci
npm run dev        # http://localhost:3000
```

## Static build

```bash
npm run build      # outputs static site to website/out/
```

When building for GitHub Pages project site, set the base path:

```bash
NEXT_PUBLIC_BASE_PATH=/li npm run build
```

The `out/` directory is the deployable static site root and is kept locally after builds (ignored by Git; CI rebuilds it).

## Deployment

`.github/workflows/pages.yml` builds the site with `npm ci` and `npm run build`, uploads `website/out` as the Pages artifact, and deploys via `actions/deploy-pages`. The workflow runs on pull requests for build verification and deploys on `main` pushes or manual `workflow_dispatch`.

Published URL: https://listudioorg.github.io/li/
