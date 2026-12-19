// 多文件模块加载与 AST 重写实现。
#include "modules.hpp"
#include "lexer.hpp"
#include "parser.hpp"
#include <algorithm>
#include <cstdio>
#include <filesystem>
#include <map>
#include <set>

namespace li {

namespace {

namespace fs = std::filesystem;

bool readSourceFile(const std::string& path, std::string& out) {
    FILE* fp = std::fopen(path.c_str(), "rb");
    if (!fp) return false;
    out.clear();
    char buf[8192];
    size_t n = 0;
    while ((n = std::fread(buf, 1, sizeof(buf), fp)) > 0) out.append(buf, n);
    bool ok = std::ferror(fp) == 0;
    std::fclose(fp);
    return ok;
}

std::string nativePath(const fs::path& p) {
    return p.lexically_normal().generic_string();
}

struct ModuleInfo {
    int id = 0;
    fs::path file;
    fs::path dir;
    std::string prefix;
    ModuleAst ast;
    // 公开导出名称 -> 合并后唯一名称
    std::map<std::string, std::string> exports;
    // 本模块可见的非限定名称 -> 合并后唯一名称
    std::map<std::string, std::string> visible;
    // 模块别名 -> 目标模块
    std::map<std::string, ModuleInfo*> aliases;
    std::map<std::string, std::string> ownSymbols;
    int state = 0; // 0 未加载，1 加载中，2 已完成
};

class ProjectLoader {
public:
    ProjectLoader(const std::string& mainPath, const SourceFile& mainSource, DiagEngine& diag)
        : diag_(diag) {
        fs::path mp(mainPath);
        mainPath_ = mp;
        mainDir_ = mp.has_parent_path() ? mp.parent_path() : fs::path(".");
        if (mainDir_.empty()) mainDir_ = fs::path(".");
        rootDir_ = findPackageRoot(mainDir_);
        mainSource_ = &mainSource;
    }

    ProjectLoadResult run() {
        ProjectLoadResult result;
        diag_.registerSource(0, *mainSource_);
        ModuleInfo* mainMod = loadModule(mainPath_, 0, nullptr, true);
        if (!mainMod) return result;
        result.ok = !diag_.hasErrors();
        result.module = std::move(merged_);
        result.dependencyPaths = dependencyPaths_;
        // 依赖哈希覆盖全部非主文件的路径与内容；无依赖时保持 0
        if (!dependencyPaths_.empty()) {
            uint64_t h = 1469598103934665603ULL;
            std::vector<std::string> sorted = dependencyPaths_;
            std::sort(sorted.begin(), sorted.end());
            for (const auto& p : sorted) {
                h ^= fnv1a64(p);
                h *= 1099511628211ULL;
                std::string content;
                if (readSourceFile(p, content)) {
                    h ^= fnv1a64(content);
                    h *= 1099511628211ULL;
                }
            }
            result.depHash = h;
        }
        return result;
    }

private:
    DiagEngine& diag_;
    fs::path mainPath_;
    fs::path mainDir_;
    fs::path rootDir_;
    const SourceFile* mainSource_ = nullptr;
    std::vector<std::unique_ptr<ModuleInfo>> modules_;
    std::vector<std::unique_ptr<ModuleInfo>> inlineTargets_;
    std::map<std::string, ModuleInfo*> byPath_;
    std::vector<std::string> dependencyPaths_;
    ModuleAst merged_;
    int nextFileId_ = 1;

    fs::path findPackageRoot(fs::path dir) {
        std::error_code ec;
        fs::path cur = fs::weakly_canonical(dir, ec);
        if (ec) cur = dir;
        fs::path start = cur;
        while (!cur.empty()) {
            if (fs::exists(cur / "李包.toml", ec) || fs::exists(cur / "li.toml", ec)) return cur;
            fs::path parent = cur.parent_path();
            if (parent == cur) break;
            cur = parent;
        }
        return start;
    }

    fs::path canonicalKey(const fs::path& p) {
        std::error_code ec;
        fs::path c = fs::weakly_canonical(p, ec);
        if (ec || c.empty()) c = p.lexically_normal();
        return c;
    }

    bool locateModule(const fs::path& base, const std::vector<std::string>& path,
                      fs::path& out, bool allowItemFallback, std::vector<std::string>& itemPath,
                      ModuleInfo* current) {
        if (path.empty()) return false;
        fs::path dir = base;
        size_t idx = 0;
        if (path[0] == "自身" || path[0] == "self") {
            idx = 1;
            dir = current ? current->dir : mainDir_;
        } else if (path[0] == "父" || path[0] == "parent") {
            while (idx < path.size() && (path[idx] == "父" || path[idx] == "parent")) {
                dir = dir.parent_path();
                if (dir.empty()) dir = fs::path(".");
                ++idx;
            }
        } else if (path[0] == "包根" || path[0] == "crate") {
            dir = rootDir_;
            idx = 1;
        }
        std::vector<std::string> segs(path.begin() + (long)idx, path.end());
        if (segs.empty()) return false;
        auto tryBuild = [&](const std::vector<std::string>& parts) -> fs::path {
            fs::path p = dir;
            for (size_t i = 0; i < parts.size(); ++i) p /= parts[i];
            p += ".李";
            std::error_code ec;
            if (fs::is_regular_file(p, ec) && !ec) return p;
            return fs::path();
        };
        fs::path full = tryBuild(segs);
        if (!full.empty()) {
            out = full;
            itemPath.clear();
            return true;
        }
        if (allowItemFallback && segs.size() >= 2) {
            std::vector<std::string> prefix(segs.begin(), segs.end() - 1);
            fs::path modFile = tryBuild(prefix);
            if (!modFile.empty()) {
                out = modFile;
                itemPath = {segs.back()};
                return true;
            }
        }
        return false;
    }

    void addDependency(const fs::path& p) {
        std::string s = nativePath(p);
        if (std::find(dependencyPaths_.begin(), dependencyPaths_.end(), s) == dependencyPaths_.end())
            dependencyPaths_.push_back(s);
    }

    ModuleInfo* loadModule(const fs::path& rawPath, int forcedFileId, ModuleInfo* current,
                           bool isMain) {
        fs::path key = canonicalKey(rawPath);
        std::string keyStr = nativePath(key);
        auto existing = byPath_.find(keyStr);
        if (existing != byPath_.end()) {
            ModuleInfo* m = existing->second;
            if (m->state == 1) {
                diag_.error("李E2010", SourceLoc{1, 1, 0, isMain ? 0 : m->id},
                            "检测到循环导入：模块 '" + keyStr + "' 正在加载中",
                            "请打破模块之间的循环依赖");
                return nullptr;
            }
            return m;
        }

        std::string content;
        if (isMain && mainSource_) {
            content = mainSource_->content;
        } else if (!readSourceFile(nativePath(rawPath), content)) {
            int fid = isMain ? 0 : (current ? current->id : 0);
            diag_.error("李E2010", SourceLoc{1, 1, 0, fid},
                        "无法读取模块文件 '" + nativePath(rawPath) + "'");
            return nullptr;
        }

        auto info = std::make_unique<ModuleInfo>();
        info->id = (int)modules_.size() + 1;
        info->file = key;
        info->dir = key.has_parent_path() ? key.parent_path() : fs::path(".");
        if (info->dir.empty()) info->dir = fs::path(".");
        info->state = 1;
        info->prefix = "模块" + std::to_string(info->id) + "_";
        ModuleInfo* mod = info.get();
        modules_.push_back(std::move(info));
        byPath_[keyStr] = mod;
        if (!isMain) addDependency(key);

        int fileId = isMain ? 0 : nextFileId_++;
        if (!isMain) {
            SourceFile sf;
            sf.path = nativePath(rawPath);
            sf.content = content;
            sf.buildIndex();
            diag_.registerSource(fileId, sf);
        } else if (forcedFileId != 0) {
            fileId = forcedFileId;
        }

        Lexer lexer(content, diag_, fileId);
        std::vector<Token> tokens = lexer.scanAll();
        Parser parser(std::move(tokens), diag_);
        mod->ast = parser.parseModule();

        // 先登记本模块顶层符号并生成内部唯一名
        for (auto& d : mod->ast.decls) {
            std::string name;
            bool pub = false;
            switch (d.kind) {
                case DeclKind::Fn:
                    if (d.fn) { name = d.fn->name; pub = d.fn->isPub; }
                    break;
                case DeclKind::Struct:
                    if (d.structDecl) { name = d.structDecl->name; pub = d.structDecl->isPub; }
                    break;
                case DeclKind::Enum:
                    if (d.enumDecl) { name = d.enumDecl->name; pub = d.enumDecl->isPub; }
                    break;
                case DeclKind::Trait:
                    if (d.traitDecl) { name = d.traitDecl->name; pub = d.traitDecl->isPub; }
                    break;
                default: break;
            }
            if (name.empty()) continue;
            std::string mangled = mod->prefix + name;
            mod->ownSymbols[name] = mangled;
            mod->visible[name] = mangled;
            if (pub) mod->exports[name] = mangled;
        }

        // 处理导入声明
        std::vector<Decl> nonImports;
        for (auto& d : mod->ast.decls) {
            if (d.kind == DeclKind::Import && d.importDecl) {
                processImport(mod, *d.importDecl);
            } else {
                nonImports.push_back(std::move(d));
            }
        }
        mod->ast.decls = std::move(nonImports);

        // 登记内联模块别名目标：模块名.公开成员 的限定访问
        std::map<std::string, ModuleInfo*> inlineViews;
        for (const auto& meta : mod->ast.inlineModules) {
            auto synth = std::make_unique<ModuleInfo>();
            synth->prefix = "内联模块" + meta.name + "_";
            synth->exports = meta.exports;
            synth->visible = meta.symbols;
            synth->ownSymbols = meta.symbols;
            synth->aliases = mod->aliases;
            ModuleInfo* sp = synth.get();
            inlineTargets_.push_back(std::move(synth));
            mod->aliases[meta.name] = sp;
            inlineViews[meta.name] = sp;
        }

        // 重写声明与顶层语句中的模块引用；内联模块内部按自身符号表改写
        for (auto& d : mod->ast.decls) {
            if (!d.inlineOwner.empty() && inlineViews.count(d.inlineOwner)) {
                ModuleInfo view;
                view.prefix = inlineViews[d.inlineOwner]->prefix;
                view.visible = inlineViews[d.inlineOwner]->visible;
                view.ownSymbols = inlineViews[d.inlineOwner]->ownSymbols;
                view.aliases = mod->aliases;
                rewriteDecl(&view, d);
            } else {
                rewriteDecl(mod, d);
            }
        }
        for (auto& st : mod->ast.topStmts) {
            if (!st->inlineOwner.empty() && inlineViews.count(st->inlineOwner)) {
                ModuleInfo view;
                view.prefix = inlineViews[st->inlineOwner]->prefix;
                view.visible = inlineViews[st->inlineOwner]->visible;
                view.ownSymbols = inlineViews[st->inlineOwner]->ownSymbols;
                view.aliases = mod->aliases;
                rewriteStmt(&view, st);
            } else {
                rewriteStmt(mod, st);
            }
        }

        // 按后序合并：依赖模块的声明与初始化语句先于当前模块
        for (auto& d : mod->ast.decls) merged_.decls.push_back(std::move(d));
        mod->ast.decls.clear();
        if (mod->ast.topStmts.empty()) {
            // 无顶层语句
        } else if (isMain) {
            for (auto& st : mod->ast.topStmts) merged_.topStmts.push_back(std::move(st));
        } else {
            // 依赖模块的顶层语句放入独立块，避免不同模块顶层变量重名
            auto blk = std::make_unique<BlockExpr>(mod->ast.topStmts.front()->loc);
            for (auto& st : mod->ast.topStmts) blk->stmts.push_back(std::move(st));
            auto exprStmt = std::make_unique<ExprStmt>(blk->loc, std::move(blk));
            merged_.topStmts.push_back(std::move(exprStmt));
        }
        mod->ast.topStmts.clear();
        mod->state = 2;
        return mod;
    }

    void processImport(ModuleInfo* mod, ImportDecl& imp) {
        if (imp.path.empty()) return;
        fs::path resolved;
        std::vector<std::string> itemPath;
        bool ok = locateModule(mod->dir, imp.path, resolved, true, itemPath, mod);
        if (!ok) {
            diag_.error("李E2010", imp.loc,
                        "无法解析模块或导入路径 '" + joinPath(imp.path) + "'",
                        "请检查文件是否存在，或使用 自身 / 父 / 包根 前缀");
            return;
        }
        ModuleInfo* target = loadModule(resolved, 0, mod, false);
        if (!target) return;

        auto importName = [&](const std::string& spec, const std::string& defaultFrom) {
            std::string name = spec;
            std::string alias = spec;
            size_t colon = spec.find(':');
            if (colon != std::string::npos) {
                name = spec.substr(0, colon);
                alias = spec.substr(colon + 1);
            } else if (!defaultFrom.empty()) {
                alias = defaultFrom;
            }
            auto it = target->exports.find(name);
            if (it == target->exports.end()) {
                diag_.error("李E2010", imp.loc,
                            "模块 '" + joinPath(imp.path) + "' 没有公开导出 '" + name + "'",
                            "请确认被导入项目带有 '公开' 标记且名称正确");
                return;
            }
            mod->visible[alias] = it->second;
            if (imp.reexport) mod->exports[alias] = it->second;
        };

        if (!itemPath.empty()) {
            // 导入 模块.项目 形式：不限定名称导入该项目，支持 为 别名
            importName(itemPath.back(), imp.alias);
            return;
        }
        if (imp.glob) {
            for (const auto& kv : target->exports) {
                mod->visible[kv.first] = kv.second;
                if (imp.reexport) mod->exports[kv.first] = kv.second;
            }
            return;
        }
        if (!imp.names.empty()) {
            for (const auto& spec : imp.names) importName(spec, "");
            return;
        }
        // 无具体项目时按模块别名导入，支持 别名.成员
        std::string alias = imp.alias.empty() ? imp.path.back() : imp.alias;
        mod->aliases[alias] = target;
        if (imp.reexport) {
            // 重导出模块别名下的公开成员
            for (const auto& kv : target->exports) mod->exports[kv.first] = kv.second;
        }
    }

    static std::string joinPath(const std::vector<std::string>& parts) {
        std::string s;
        for (size_t i = 0; i < parts.size(); ++i) {
            if (i) s += ".";
            s += parts[i];
        }
        return s;
    }

    std::string lookupModuleMember(ModuleInfo* mod, const std::string& alias,
                                   const std::string& member) const {
        auto ait = mod->aliases.find(alias);
        if (ait == mod->aliases.end()) return std::string();
        auto eit = ait->second->exports.find(member);
        if (eit == ait->second->exports.end()) return std::string();
        return eit->second;
    }

    void rewriteType(ModuleInfo* mod, TypePtr& t) {
        if (!t) return;
        for (auto& a : t->args) rewriteType(mod, a);
        rewriteType(mod, t->ret);
        if (t->kind == TypeNode::Kind::Dynamic || t->kind == TypeNode::Kind::Named) {
            std::string& n = t->name;
            auto vit = mod->visible.find(n);
            if (vit != mod->visible.end()) {
                n = vit->second;
                return;
            }
            size_t dot = n.find('.');
            if (dot != std::string::npos) {
                std::string alias = n.substr(0, dot);
                std::string member = n.substr(dot + 1);
                std::string mangled = lookupModuleMember(mod, alias, member);
                if (!mangled.empty()) n = mangled;
            }
        }
    }

    void rewriteFn(ModuleInfo* mod, FnDecl& fn) {
        for (auto& p : fn.params) rewriteType(mod, p.type);
        rewriteType(mod, fn.retType);
        if (fn.body) rewriteBlock(mod, fn.body.get());
    }

    void rewriteDecl(ModuleInfo* mod, Decl& d) {
        switch (d.kind) {
            case DeclKind::Fn:
                if (d.fn) {
                    rewriteFn(mod, *d.fn);
                    auto it = mod->ownSymbols.find(d.fn->name);
                    if (it != mod->ownSymbols.end()) d.fn->name = it->second;
                }
                break;
            case DeclKind::Struct:
                if (d.structDecl) {
                    for (auto& f : d.structDecl->fields) rewriteType(mod, f.type);
                    auto it = mod->ownSymbols.find(d.structDecl->name);
                    if (it != mod->ownSymbols.end()) d.structDecl->name = it->second;
                }
                break;
            case DeclKind::Enum:
                if (d.enumDecl) {
                    for (auto& v : d.enumDecl->variants)
                        for (auto& f : v.fields) rewriteType(mod, f);
                    auto it = mod->ownSymbols.find(d.enumDecl->name);
                    if (it != mod->ownSymbols.end()) d.enumDecl->name = it->second;
                }
                break;
            case DeclKind::Trait:
                if (d.traitDecl) {
                    for (auto& m : d.traitDecl->methods) rewriteFn(mod, m);
                    auto it = mod->ownSymbols.find(d.traitDecl->name);
                    if (it != mod->ownSymbols.end()) d.traitDecl->name = it->second;
                }
                break;
            case DeclKind::Impl:
                if (d.implDecl) {
                    if (!d.implDecl->traitName.empty()) {
                        auto it = mod->visible.find(d.implDecl->traitName);
                        if (it != mod->visible.end()) d.implDecl->traitName = it->second;
                    }
                    if (!d.implDecl->typeName.empty()) {
                        auto it = mod->visible.find(d.implDecl->typeName);
                        if (it != mod->visible.end()) d.implDecl->typeName = it->second;
                        else {
                            size_t dot = d.implDecl->typeName.find('.');
                            if (dot != std::string::npos) {
                                std::string alias = d.implDecl->typeName.substr(0, dot);
                                std::string member = d.implDecl->typeName.substr(dot + 1);
                                std::string mangled = lookupModuleMember(mod, alias, member);
                                if (!mangled.empty()) d.implDecl->typeName = mangled;
                            }
                        }
                    }
                    for (auto& m : d.implDecl->methods) rewriteFn(mod, m);
                }
                break;
            case DeclKind::Import:
                break;
        }
    }

    void rewritePattern(ModuleInfo* mod, PatPtr& p) {
        if (!p) return;
        if (p->kind == Pattern::Kind::Variant) {
            if (!p->moduleAlias.empty()) {
                std::string mangled = lookupModuleMember(mod, p->moduleAlias, p->enumName);
                if (!mangled.empty()) p->enumName = mangled;
                p->moduleAlias.clear();
            }
            if (!p->enumName.empty()) {
                auto it = mod->visible.find(p->enumName);
                if (it != mod->visible.end()) p->enumName = it->second;
            }
        }
        if (p->kind == Pattern::Kind::Struct && !p->name.empty()) {
            if (!p->moduleAlias.empty()) {
                std::string mangled = lookupModuleMember(mod, p->moduleAlias, p->name);
                if (!mangled.empty()) p->name = mangled;
                p->moduleAlias.clear();
            }
            auto it = mod->visible.find(p->name);
            if (it != mod->visible.end()) p->name = it->second;
            else {
                size_t dot = p->name.find('.');
                if (dot != std::string::npos) {
                    std::string alias = p->name.substr(0, dot);
                    std::string member = p->name.substr(dot + 1);
                    std::string mangled = lookupModuleMember(mod, alias, member);
                    if (!mangled.empty()) p->name = mangled;
                }
            }
        }
        if (p->literal) rewriteExpr(mod, p->literal);
        for (auto& sub : p->sub) rewritePattern(mod, sub);
        for (auto& f : p->fields) rewritePattern(mod, f.second);
        rewritePattern(mod, p->inner);
    }

    void rewriteBlock(ModuleInfo* mod, BlockExpr* b) {
        if (!b) return;
        for (auto& st : b->stmts) rewriteStmt(mod, st);
        rewriteExpr(mod, b->tail);
    }

    void rewriteStmt(ModuleInfo* mod, StmtPtr& s) {
        if (!s) return;
        switch (s->kind) {
            case Stmt::Kind::Let: {
                auto* l = static_cast<LetStmt*>(s.get());
                rewriteType(mod, l->type);
                rewriteExpr(mod, l->init);
                break;
            }
            case Stmt::Kind::Expr:
                rewriteExpr(mod, static_cast<ExprStmt*>(s.get())->expr);
                break;
            case Stmt::Kind::Return:
                rewriteExpr(mod, static_cast<ReturnStmt*>(s.get())->value);
                break;
            case Stmt::Kind::While: {
                auto* w = static_cast<WhileStmt*>(s.get());
                rewriteExpr(mod, w->cond);
                rewriteBlock(mod, w->body.get());
                break;
            }
            case Stmt::Kind::For: {
                auto* f = static_cast<ForStmt*>(s.get());
                rewriteExpr(mod, f->iterable);
                rewriteBlock(mod, f->body.get());
                break;
            }
            case Stmt::Kind::Loop:
                rewriteBlock(mod, static_cast<LoopStmt*>(s.get())->body.get());
                break;
            case Stmt::Kind::Break:
            case Stmt::Kind::Continue:
                break;
        }
    }

    void rewriteExpr(ModuleInfo* mod, ExprPtr& e) {
        if (!e) return;
        switch (e->kind) {
            case Expr::Kind::Ident: {
                auto* id = static_cast<IdentExpr*>(e.get());
                if (mod->aliases.count(id->name)) break;
                auto it = mod->visible.find(id->name);
                if (it != mod->visible.end()) id->name = it->second;
                break;
            }
            case Expr::Kind::Unary:
                rewriteExpr(mod, static_cast<UnaryExpr*>(e.get())->operand);
                break;
            case Expr::Kind::Binary: {
                auto* b = static_cast<BinaryExpr*>(e.get());
                rewriteExpr(mod, b->left);
                rewriteExpr(mod, b->right);
                break;
            }
            case Expr::Kind::Assign: {
                auto* a = static_cast<AssignExpr*>(e.get());
                rewriteExpr(mod, a->target);
                rewriteExpr(mod, a->value);
                break;
            }
            case Expr::Kind::Call: {
                auto* c = static_cast<CallExpr*>(e.get());
                rewriteExpr(mod, c->callee);
                for (auto& a : c->args) rewriteExpr(mod, a);
                break;
            }
            case Expr::Kind::MethodCall: {
                auto* mc = static_cast<MethodCallExpr*>(e.get());
                // 模块别名限定调用：别名.函数(...) 转为唯一名称调用
                if (mc->receiver && mc->receiver->kind == Expr::Kind::Ident) {
                    auto* rid = static_cast<IdentExpr*>(mc->receiver.get());
                    std::string mangled = lookupModuleMember(mod, rid->name, mc->method);
                    if (!mangled.empty()) {
                        auto call = std::make_unique<CallExpr>(mc->loc);
                        call->callee = std::make_unique<IdentExpr>(mc->methodLoc, mangled);
                        for (auto& a : mc->args) {
                            rewriteExpr(mod, a);
                            call->args.push_back(std::move(a));
                        }
                        e = std::move(call);
                        return;
                    }
                }
                rewriteExpr(mod, mc->receiver);
                for (auto& a : mc->args) rewriteExpr(mod, a);
                break;
            }
            case Expr::Kind::Field: {
                auto* f = static_cast<FieldExpr*>(e.get());
                if (f->object && f->object->kind == Expr::Kind::Ident) {
                    auto* oid = static_cast<IdentExpr*>(f->object.get());
                    std::string mangled = lookupModuleMember(mod, oid->name, f->field);
                    if (!mangled.empty()) {
                        e = std::make_unique<IdentExpr>(f->loc, mangled);
                        return;
                    }
                }
                rewriteExpr(mod, f->object);
                break;
            }
            case Expr::Kind::Index: {
                auto* ix = static_cast<IndexExpr*>(e.get());
                rewriteExpr(mod, ix->object);
                rewriteExpr(mod, ix->index);
                rewriteExpr(mod, ix->start);
                rewriteExpr(mod, ix->end);
                break;
            }
            case Expr::Kind::StructLit: {
                auto* sl = static_cast<StructLitExpr*>(e.get());
                if (!sl->moduleAlias.empty()) {
                    std::string mangled = lookupModuleMember(mod, sl->moduleAlias, sl->typeName);
                    if (!mangled.empty()) sl->typeName = mangled;
                    sl->moduleAlias.clear();
                }
                auto it = mod->visible.find(sl->typeName);
                if (it != mod->visible.end()) sl->typeName = it->second;
                else {
                    size_t dot = sl->typeName.find('.');
                    if (dot != std::string::npos) {
                        std::string alias = sl->typeName.substr(0, dot);
                        std::string member = sl->typeName.substr(dot + 1);
                        std::string mangled = lookupModuleMember(mod, alias, member);
                        if (!mangled.empty()) sl->typeName = mangled;
                    }
                }
                for (auto& v : sl->fieldValues) rewriteExpr(mod, v);
                break;
            }
            case Expr::Kind::ListLit:
                for (auto& x : static_cast<ListLitExpr*>(e.get())->elements) rewriteExpr(mod, x);
                break;
            case Expr::Kind::MapLit:
                for (auto& kv : static_cast<MapLitExpr*>(e.get())->entries) {
                    rewriteExpr(mod, kv.first);
                    rewriteExpr(mod, kv.second);
                }
                break;
            case Expr::Kind::Block:
                rewriteBlock(mod, static_cast<BlockExpr*>(e.get()));
                break;
            case Expr::Kind::If: {
                auto* i = static_cast<IfExpr*>(e.get());
                rewriteExpr(mod, i->cond);
                rewriteExpr(mod, i->thenBranch);
                rewriteExpr(mod, i->elseBranch);
                break;
            }
            case Expr::Kind::Match: {
                auto* m = static_cast<MatchExpr*>(e.get());
                rewriteExpr(mod, m->scrutinee);
                for (auto& arm : m->arms) {
                    rewritePattern(mod, arm.pattern);
                    rewriteExpr(mod, arm.guard);
                    rewriteExpr(mod, arm.body);
                }
                break;
            }
            case Expr::Kind::Closure: {
                auto* cl = static_cast<ClosureExpr*>(e.get());
                for (auto& p : cl->params) rewriteType(mod, p.type);
                rewriteType(mod, cl->retType);
                rewriteExpr(mod, cl->body);
                break;
            }
            case Expr::Kind::Try:
                rewriteExpr(mod, static_cast<TryExpr*>(e.get())->operand);
                break;
            case Expr::Kind::Cast: {
                auto* c = static_cast<CastExpr*>(e.get());
                rewriteExpr(mod, c->operand);
                rewriteType(mod, c->targetType);
                break;
            }
            case Expr::Kind::Range: {
                auto* r = static_cast<RangeExpr*>(e.get());
                rewriteExpr(mod, r->start);
                rewriteExpr(mod, r->end);
                break;
            }
            case Expr::Kind::FormatStr: {
                auto* fs = static_cast<FormatStrExpr*>(e.get());
                for (auto& part : fs->parts)
                    if (part.isExpr) rewriteExpr(mod, part.expr);
                break;
            }
            default:
                break;
        }
    }
};

} // namespace

ProjectLoadResult loadProject(const std::string& mainPath, const SourceFile& mainSource,
                              DiagEngine& diag) {
    ProjectLoader loader(mainPath, mainSource, diag);
    return loader.run();
}

} // namespace li
