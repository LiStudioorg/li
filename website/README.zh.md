# li 官方网站

[English](README.md) | **简体中文**

**li** 语言官方网站，使用 **Next.js 16（App Router）** 编写，并通过静态导出部署到 GitHub Pages。

## 仓库与备份镜像

- **主仓库（唯一事实来源）：** <https://github.com/LiStudioorg/li>
- **备份仓库：** <https://gitea.com/LiStudioorg/li> · <https://codeberg.org/LiStudioorg/li>

## 路由

| 路由 | 语言 | 内容 |
|---|---|---|
| `/` | English | 英文首页 |
| `/zh/` | 简体中文 | 中文首页 |
| `/docs/` | English | 完整英文文档（8 个章节） |
| `/zh/docs/` | 简体中文 | 完整中文文档（8 个章节） |

所有页面顶部都有中英文切换，默认英文。文档包含：概览、快速开始、语言导览、工具链架构、原生后端与目标、自举与恢复、路线图与性能目标、CLI 参考。

## 本地开发

```bash
cd website
npm ci
npm run dev        # http://localhost:3000
```

## 静态构建

```bash
npm run build      # 静态产物输出到 website/out/
```

部署到 GitHub Pages 项目站点时需要设置基础路径：

```bash
NEXT_PUBLIC_BASE_PATH=/li npm run build
```

构建完成后保留 `website/out/` 作为可直接部署的静态站点根目录（已加入 .gitignore，由 CI 重新构建）。

## 部署

`.github/workflows/pages.yml` 使用 `npm ci` 与 `npm run build` 构建，上传 `website/out` 作为 Pages 产物，并通过 `actions/deploy-pages` 部署。工作流在 Pull Request 时执行构建校验，在 `main` 推送或手动 `workflow_dispatch` 时部署。

线上地址：https://listudioorg.github.io/li/
