// 语义分析与类型检查实现
#include "sema.hpp"
#include "builtins.hpp"
#include <algorithm>
#include <set>

namespace li {

SType makeType(SK k) { SType t; t.kind = k; return t; }

SType makeNamed(SK k, const std::string& name) {
    SType t;
    t.kind = k;
    t.name = name;
    return t;
}

SType optionOf(const SType& inner) {
    SType t = makeType(SK::Option);
    t.args.push_back(inner);
    return t;
}
SType resultOf(const SType& ok, const SType& err) {
    SType t = makeType(SK::Result);
    t.args.push_back(ok);
    t.args.push_back(err);
    return t;
}
SType listOf(const SType& elem) {
    SType t = makeType(SK::List);
    t.args.push_back(elem);
    return t;
}

std::string typeToString(const SType& t) {
    switch (t.kind) {
        case SK::Unknown: return "未知";
        case SK::Unit: return "无";
        case SK::Bool: return "布尔";
        case SK::Int: return "整数";
        case SK::Float: return "浮点";
        case SK::Char: return "字符";
        case SK::Text: return "文本";
        case SK::List: return "列表<" + (t.args.empty() ? std::string("未知") : typeToString(t.args[0])) + ">";
        case SK::Map:
            return "映射<" + (t.args.size() > 0 ? typeToString(t.args[0]) : std::string("未知")) +
                   ", " + (t.args.size() > 1 ? typeToString(t.args[1]) : std::string("未知")) + ">";
        case SK::Option: return "选项<" + (t.args.empty() ? std::string("未知") : typeToString(t.args[0])) + ">";
        case SK::Result:
            return "结果<" + (t.args.size() > 0 ? typeToString(t.args[0]) : std::string("未知")) +
                   ", " + (t.args.size() > 1 ? typeToString(t.args[1]) : std::string("未知")) + ">";
        case SK::Box: return "盒<" + (t.args.empty() ? std::string("未知") : typeToString(t.args[0])) + ">";
        case SK::Struct: return t.name;
        case SK::Enum: return t.name;
        case SK::Fn: {
            std::string s = "函数(";
            for (size_t i = 0; i < t.args.size(); ++i) {
                if (i) s += ", ";
                s += typeToString(t.args[i]);
            }
            s += ")";
            if (t.ret) s += " -> " + typeToString(*t.ret);
            return s;
        }
        case SK::Dynamic: return "动态 " + t.name;
    }
    return "未知";
}

Sema::Sema(ModuleAst& module, DiagEngine& diag) : mod_(module), diag_(diag) {
    // 预置 选项 / 结果 两个内置枚举
    typeDecls["选项"] = makeNamed(SK::Enum, "选项");
    typeDecls["结果"] = makeNamed(SK::Enum, "结果");
    enumVariantOrder_["选项"] = {"无", "有"};
    enumVariantOrder_["结果"] = {"成功", "失败"};
    enumVariants_["选项"]["无"] = {};
    enumVariants_["选项"]["有"] = {makeType(SK::Unknown)};
    enumVariants_["结果"]["成功"] = {makeType(SK::Unknown)};
    enumVariants_["结果"]["失败"] = {makeType(SK::Unknown)};
}

void Sema::pushGenerics(const std::vector<std::string>& names) {
    std::unordered_map<std::string, bool> m;
    for (const auto& n : names) m[n] = true;
    genericScopes_.push_back(std::move(m));
}

void Sema::popGenerics() {
    if (!genericScopes_.empty()) genericScopes_.pop_back();
}

bool Sema::isGenericName(const std::string& name) const {
    for (auto it = genericScopes_.rbegin(); it != genericScopes_.rend(); ++it) {
        if (it->count(name)) return true;
    }
    return false;
}

std::vector<std::string> Sema::methodNamesFor(const SType& recv) const {
    std::vector<std::string> out;
    auto it = methods_.find(recv.name);
    if (it != methods_.end()) {
        for (const auto& kv : it->second) out.push_back(kv.first);
    }
    switch (recv.kind) {
        case SK::Text:
            out.insert(out.end(), {"长度", "字节长度", "字符数", "包含", "开头是", "结尾是",
                                   "查找", "去前缀", "去后缀",
                                   "切片", "分割", "替换", "转大写", "转小写", "去空白",
                                   "重复", "字符列表", "解析整数", "解析浮点", "转文本"});
            break;
        case SK::List:
            out.insert(out.end(), {"推入", "弹出", "获取", "设置", "长度", "包含",
                                   "查找", "排序", "合并",
                                   "切片", "反转", "清空", "转列表"});
            break;
        case SK::Map:
            out.insert(out.end(), {"插入", "设置", "获取", "获取或", "包含", "删除", "长度",
                                   "键列表", "值列表", "清空"});
            break;
        case SK::Dynamic: {
            auto tit = traitMethods_.find(recv.name);
            if (tit != traitMethods_.end()) {
                for (const auto& kv : tit->second) out.push_back(kv.first);
            }
            break;
        }
        case SK::Option:
            out.insert(out.end(), {"解包", "解包或", "是成功", "是失败", "映射"});
            break;
        case SK::Result:
            out.insert(out.end(), {"解包", "解包或", "是成功", "是失败", "映射",
                                   "映射错误", "带上下文"});
            break;
        case SK::Box:
            out.insert(out.end(), {"取值", "设置"});
            break;
        default: break;
    }
    return out;
}

void Sema::pushScope(SourceLoc loc) {
    Scope s;
    s.loc = loc;
    scopes_.push_back(std::move(s));
}

void Sema::popScope() {
    if (scopes_.empty()) return;
    Scope& s = scopes_.back();
    for (const auto& kv : s.vars) {
        const VarInfo& v = kv.second;
        if (!v.used && !kv.first.empty() && kv.first[0] != '_' && kv.first != "自身") {
            diag_.warning("李W3001", v.loc, "未使用的变量 '" + kv.first + "'",
                          "可使用 '_' 前缀命名以表示有意忽略，或移除该声明");
        }
    }
    scopes_.pop_back();
}

typename Sema::VarInfo* Sema::lookupVar(const std::string& name) {
    for (auto it = scopes_.rbegin(); it != scopes_.rend(); ++it) {
        auto f = it->vars.find(name);
        if (f != it->vars.end()) return &f->second;
    }
    return nullptr;
}

void Sema::markUsed(const std::string& name) {
    for (auto it = scopes_.rbegin(); it != scopes_.rend(); ++it) {
        auto f = it->vars.find(name);
        if (f != it->vars.end()) { f->second.used = true; return; }
    }
}

bool Sema::declareVar(const std::string& name, const VarInfo& info, SourceLoc loc) {
    (void)loc;
    if (scopes_.empty()) pushScope(loc);
    scopes_.back().vars[name] = info;
    return true;
}

std::vector<std::string> Sema::visibleNames() const {
    std::set<std::string> uniq;
    for (auto it = scopes_.rbegin(); it != scopes_.rend(); ++it) {
        for (const auto& kv : it->vars) uniq.insert(kv.first);
    }
    for (const auto& kv : fnSigs) uniq.insert(kv.first);
    for (const auto& kv : typeDecls) uniq.insert(kv.first);
    for (const auto& kv : builtinNameTable()) {
        if (!kv.first.empty() && kv.first[0] != '_') uniq.insert(kv.first);
    }
    return std::vector<std::string>(uniq.begin(), uniq.end());
}

SType Sema::resolveTypeOrUnknown(const TypePtr& t, const std::string& selfTypeName) {
    if (!t) return makeType(SK::Unknown);
    return resolveType(t.get(), false, selfTypeName);
}

SType Sema::resolveType(const TypeNode* t, bool selfIsUnknown, const std::string& selfTypeName) {
    if (!t) return makeType(SK::Unknown);
    if (t->kind == TypeNode::Kind::Array) {
        SType elem = t->args.empty() ? makeType(SK::Unknown) : resolveType(t->args[0].get());
        return listOf(elem);
    }
    if (t->kind == TypeNode::Kind::Function) {
        SType ft = makeType(SK::Fn);
        for (const auto& a : t->args) ft.args.push_back(resolveType(a.get()));
        ft.ret = std::make_shared<SType>(t->ret ? resolveType(t->ret.get()) : makeType(SK::Unit));
        return ft;
    }
    if (t->kind == TypeNode::Kind::Dynamic) {
        return makeNamed(SK::Dynamic, t->name);
    }
    const std::string& n = t->name;
    if (n == "自身" || n == "Self") {
        if (selfIsUnknown || selfTypeName.empty()) return makeType(SK::Unknown);
        auto it = typeDecls.find(selfTypeName);
        if (it != typeDecls.end()) return it->second;
        return makeNamed(SK::Struct, selfTypeName);
    }
    // 基础类型与别名
    if (n == "整数" || n == "整数64" || n == "整数32" || n == "整数16" || n == "整数8" ||
        n == "整数128" || n == "i64" || n == "i32" || n == "i16" || n == "i8" || n == "int" ||
        n == "无符号整数" || n == "无符号整数64" || n == "无符号整数32" || n == "无符号整数16" ||
        n == "无符号整数8" || n == "u64" || n == "u32" || n == "u16" || n == "u8" ||
        n == "字节" || n == "usize" || n == "isize") {
        return makeType(SK::Int);
    }
    if (n == "浮点" || n == "浮点64" || n == "浮点32" || n == "f64" || n == "f32" || n == "float") {
        return makeType(SK::Float);
    }
    if (n == "布尔" || n == "bool") return makeType(SK::Bool);
    if (n == "字符" || n == "char") return makeType(SK::Char);
    if (n == "文本" || n == "文本构建器" || n == "String" || n == "str") return makeType(SK::Text);
    if (n == "无" || n == "unit" || n == "()") return makeType(SK::Unit);
    if (n == "列表" || n == "List" || n == "Vec" || n == "切片" || n == "Slice" || n == "数组") {
        SType elem = t->args.empty() ? makeType(SK::Unknown) : resolveType(t->args[0].get());
        return listOf(elem);
    }
    if (n == "映射" || n == "Map" || n == "字典") {
        SType k = t->args.size() > 0 ? resolveType(t->args[0].get()) : makeType(SK::Unknown);
        SType v = t->args.size() > 1 ? resolveType(t->args[1].get()) : makeType(SK::Unknown);
        SType m = makeType(SK::Map);
        m.args = {k, v};
        return m;
    }
    if (n == "选项" || n == "Option") {
        SType inner = t->args.empty() ? makeType(SK::Unknown) : resolveType(t->args[0].get());
        return optionOf(inner);
    }
    if (n == "结果" || n == "Result") {
        SType ok = t->args.size() > 0 ? resolveType(t->args[0].get()) : makeType(SK::Unknown);
        SType er = t->args.size() > 1 ? resolveType(t->args[1].get()) : makeType(SK::Unknown);
        return resultOf(ok, er);
    }
    if (n == "盒" || n == "Box" || n == "互斥" || n == "原子" || n == "单元" || n == "通道") {
        SType inner = t->args.empty() ? makeType(SK::Unknown) : resolveType(t->args[0].get());
        SType b = makeType(SK::Box);
        b.args.push_back(inner);
        return b;
    }
    if (isGenericName(n)) return makeType(SK::Unknown);
    auto it = typeDecls.find(n);
    if (it != typeDecls.end()) return it->second;
    std::vector<std::string> cands;
    for (const auto& kv : typeDecls) cands.push_back(kv.first);
    auto sug = suggestNames(n, cands);
    std::string hint = sug.empty() ? "请检查类型名拼写，或确认已声明对应的 结构 / 枚举"
                                   : "你是否想写 '" + sug[0] + "'？";
    diag_.error("李E3011", t->loc, "未知类型 '" + n + "'", hint);
    return makeType(SK::Unknown);
}

void Sema::collectDecls() {
    for (auto& d : mod_.decls) {
        if (d.kind == DeclKind::Struct && d.structDecl) {
            const std::string& name = d.structDecl->name;
            if (name.empty()) continue;
            if (typeDecls.count(name) && (name == "选项" || name == "结果")) {
                diag_.error("李E3003", d.structDecl->loc, "类型名 '" + name + "' 与内置类型冲突");
                continue;
            }
            if (structDecls_.count(name) || enumDecls_.count(name)) {
                diag_.error("李E3003", d.structDecl->loc, "类型 '" + name + "' 重复定义");
                continue;
            }
            structDecls_[name] = d.structDecl.get();
            typeDecls[name] = makeNamed(SK::Struct, name);
        } else if (d.kind == DeclKind::Enum && d.enumDecl) {
            const std::string& name = d.enumDecl->name;
            if (name.empty()) continue;
            if (name == "选项" || name == "结果" || structDecls_.count(name) || enumDecls_.count(name)) {
                diag_.error("李E3003", d.enumDecl->loc, "类型 '" + name + "' 重复定义或与内置类型冲突");
                continue;
            }
            enumDecls_[name] = d.enumDecl.get();
            typeDecls[name] = makeNamed(SK::Enum, name);
        } else if (d.kind == DeclKind::Trait && d.traitDecl) {
            const std::string& name = d.traitDecl->name;
            if (name.empty()) continue;
            if (traitDecls_.count(name)) {
                diag_.error("李E3003", d.traitDecl->loc, "特征 '" + name + "' 重复定义");
                continue;
            }
            traitDecls_[name] = d.traitDecl.get();
        }
    }
    // 解析结构字段与枚举变体
    for (auto& kv : structDecls_) {
        StructDecl* st = kv.second;
        pushGenerics(st->generics);
        for (const auto& f : st->fields) {
            if (structFields_[st->name].count(f.name)) {
                diag_.error("李E3003", f.loc, "结构 '" + st->name + "' 的字段 '" + f.name + "' 重复定义");
                continue;
            }
            structFields_[st->name][f.name] = resolveType(f.type.get());
        }
        popGenerics();
    }
    for (auto& kv : enumDecls_) {
        EnumDecl* en = kv.second;
        pushGenerics(en->generics);
        auto& order = enumVariantOrder_[en->name];
        for (const auto& v : en->variants) {
            if (enumVariants_[en->name].count(v.name)) {
                diag_.error("李E3003", v.loc, "枚举 '" + en->name + "' 的变体 '" + v.name + "' 重复定义");
                continue;
            }
            order.push_back(v.name);
            std::vector<SType> fields;
            for (const auto& ft : v.fields) fields.push_back(resolveType(ft.get()));
            enumVariants_[en->name][v.name] = std::move(fields);
        }
        popGenerics();
    }
    // 收集特征方法签名（用于动态分发检查）
    for (auto& d : mod_.decls) {
        if (d.kind != DeclKind::Trait || !d.traitDecl) continue;
        TraitDecl* tr = d.traitDecl.get();
        for (auto& tm : tr->methods) {
            if (tm.name.empty()) continue;
            MethodSig sig;
            sig.ret = tm.retType ? resolveType(tm.retType.get(), false, "") : makeType(SK::Unit);
            for (size_t i = 0; i < tm.params.size(); ++i) {
                if (i == 0 && tm.params[i].name == "自身")
                    sig.params.push_back(makeType(SK::Unknown));
                else
                    sig.params.push_back(resolveTypeOrUnknown(tm.params[i].type, ""));
            }
            traitMethods_[tr->name][tm.name] = sig;
        }
    }
    // 收集函数签名
    for (auto& d : mod_.decls) {
        if (d.kind == DeclKind::Fn && d.fn) {
            FnDecl* fn = d.fn.get();
            if (fn->name.empty()) continue;
            if (fnSigs.count(fn->name)) {
                diag_.error("李E3003", fn->loc, "函数 '" + fn->name + "' 重复定义");
                continue;
            }
            pushGenerics(fn->generics);
            SType ft = makeType(SK::Fn);
            ft.name = fn->name;
            for (const auto& p : fn->params) ft.args.push_back(resolveTypeOrUnknown(p.type));
            ft.ret = std::make_shared<SType>(fn->retType ? resolveType(fn->retType.get())
                                                         : makeType(SK::Unit));
            popGenerics();
            fnSigs[fn->name] = ft;
            fnDecls_[fn->name] = fn;
        } else if (d.kind == DeclKind::Impl && d.implDecl) {
            ImplDecl* im = d.implDecl.get();
            const TraitDecl* traitDecl = nullptr;
            if (!im->traitName.empty()) {
                auto tit = traitDecls_.find(im->traitName);
                if (tit == traitDecls_.end()) {
                    std::vector<std::string> cands;
                    for (const auto& kv : traitDecls_) cands.push_back(kv.first);
                    auto sug = suggestNames(im->traitName, cands);
                    diag_.error("李E3011", im->loc, "未知特征 '" + im->traitName + "'",
                                sug.empty() ? "请检查特征名拼写，或确认已声明对应的 特征"
                                            : "你是否想写 '" + sug[0] + "'？");
                    continue;
                }
                traitDecl = tit->second;
            }
            if (!typeDecls.count(im->typeName)) {
                auto cands = std::vector<std::string>();
                for (const auto& kv : typeDecls) cands.push_back(kv.first);
                auto sug = suggestNames(im->typeName, cands);
                diag_.error("李E3011", im->loc, "为未知类型 '" + im->typeName + "' 实现方法",
                            sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                continue;
            }
            pushGenerics(im->generics);
            for (auto& m : im->methods) {
                if (m.name.empty()) continue;
                if (methods_[im->typeName].count(m.name)) {
                    diag_.error("李E3003", m.loc, "类型 '" + im->typeName + "' 的方法 '" + m.name + "' 重复定义");
                    continue;
                }
                pushGenerics(m.generics);
                MethodSig sig;
                sig.ret = m.retType ? resolveType(m.retType.get(), false, im->typeName) : makeType(SK::Unit);
                for (size_t i = 0; i < m.params.size(); ++i) {
                    if (i == 0 && (m.params[i].name == "自身"))
                        sig.params.push_back(makeNamed(SK::Struct, im->typeName));
                    else
                        sig.params.push_back(resolveTypeOrUnknown(m.params[i].type, im->typeName));
                }
                popGenerics();
                methods_[im->typeName][m.name] = sig;
                MethodDeclEntry entry;
                entry.fn = &m;
                entry.selfType = im->typeName;
                entry.generics = im->generics;
                methodDecls_.push_back(std::move(entry));
            }
            // 校验特征实现契约：必需方法齐全且参数数量一致
            if (traitDecl) {
                for (const auto& tm : traitDecl->methods) {
                    if (tm.name.empty()) continue;
                    const FnDecl* implFn = nullptr;
                    for (const auto& m : im->methods) {
                        if (m.name == tm.name) { implFn = &m; break; }
                    }
                    if (!implFn) {
                        if (!tm.body) {
                            diag_.error("李E3019", im->loc,
                                        "类型 '" + im->typeName + "' 未实现特征 '" + traitDecl->name +
                                            "' 的必需方法 '" + tm.name + "'",
                                        "请在 实现 " + traitDecl->name + " 为 " + im->typeName +
                                            " 块中补充定义 定义 " + tm.name + "(...)");
                        } else if (!methods_[im->typeName].count(tm.name)) {
                            // 特征默认方法：未在实现块显式覆盖时继承到该类型
                            pushGenerics(tm.generics);
                            MethodSig sig;
                            sig.ret = tm.retType ? resolveType(tm.retType.get(), false, im->typeName)
                                                 : makeType(SK::Unit);
                            for (size_t i = 0; i < tm.params.size(); ++i) {
                                if (i == 0 && tm.params[i].name == "自身")
                                    sig.params.push_back(makeNamed(SK::Struct, im->typeName));
                                else
                                    sig.params.push_back(resolveTypeOrUnknown(tm.params[i].type, im->typeName));
                            }
                            popGenerics();
                            methods_[im->typeName][tm.name] = sig;
                            MethodDeclEntry de;
                            de.fn = const_cast<FnDecl*>(&tm);
                            de.selfType = im->typeName;
                            de.generics = im->generics;
                            methodDecls_.push_back(std::move(de));
                        }
                        continue;
                    }
                    if (implFn->params.size() != tm.params.size()) {
                        diag_.error("李E3018", implFn->loc,
                                    "方法 '" + im->typeName + "." + tm.name + "' 参数数量与特征 '" +
                                        traitDecl->name + "' 不一致：期望 " +
                                        std::to_string(tm.params.size()) + " 个，实际为 " +
                                        std::to_string(implFn->params.size()) + " 个");
                    }
                }
            }
            popGenerics();
        } else if (d.kind == DeclKind::Import) {
            diag_.error("李E2010", d.loc, "模块导入在当前核心实现中尚未启用",
                        "文件模块解析已列入路线图，请先使用单文件程序");
        }
    }
}

bool Sema::assignable(const SType& expected, const SType& actual) const {
    if (expected.kind == SK::Unknown || actual.kind == SK::Unknown) return true;
    if (expected.kind == SK::Dynamic || actual.kind == SK::Dynamic) return true;
    if (expected.kind != actual.kind) {
        if (expected.kind == SK::Float && actual.kind == SK::Int && actual.literalInt) return true;
        return false;
    }
    switch (expected.kind) {
        case SK::Struct:
        case SK::Enum:
            return expected.name == actual.name;
        case SK::List:
        case SK::Option:
        case SK::Box:
            if (expected.args.empty() || actual.args.empty()) return true;
            return assignable(expected.args[0], actual.args[0]);
        case SK::Map:
        case SK::Result:
            if (expected.args.size() < 2 || actual.args.size() < 2) return true;
            return assignable(expected.args[0], actual.args[0]) &&
                   assignable(expected.args[1], actual.args[1]);
        case SK::Fn:
            if (!expected.ret || !actual.ret) return true;
            return assignable(*expected.ret, *actual.ret);
        default:
            return true;
    }
}

SType Sema::unify(const SType& a, const SType& b) {
    if (a.kind == SK::Unknown) return b;
    if (b.kind == SK::Unknown) return a;
    if (a.kind == SK::Float && b.kind == SK::Int && b.literalInt) return a;
    if (b.kind == SK::Float && a.kind == SK::Int && a.literalInt) return b;
    if (a.kind == b.kind) {
        if (a.kind == SK::Struct || a.kind == SK::Enum) {
            if (a.name == b.name) return a;
            return makeType(SK::Unknown);
        }
        if (a.kind == SK::List && !a.args.empty() && !b.args.empty())
            return listOf(unify(a.args[0], b.args[0]));
        if (a.kind == SK::Option && !a.args.empty() && !b.args.empty())
            return optionOf(unify(a.args[0], b.args[0]));
        if (a.kind == SK::Result && a.args.size() >= 2 && b.args.size() >= 2)
            return resultOf(unify(a.args[0], b.args[0]), unify(a.args[1], b.args[1]));
        if (a.kind == SK::Map && a.args.size() >= 2 && b.args.size() >= 2) {
            SType m = makeType(SK::Map);
            m.args = {unify(a.args[0], b.args[0]), unify(a.args[1], b.args[1])};
            return m;
        }
        return a;
    }
    return makeType(SK::Unknown);
}

void Sema::expectAssignable(const SType& expected, const SType& actual, SourceLoc loc,
                            const std::string& context) {
    if (!assignable(expected, actual)) {
        diag_.error("李E3006", loc,
                    context + " 类型不匹配：期望 " + typeToString(expected) +
                    "，实际为 " + typeToString(actual),
                    "该语言不进行隐式转换，请使用 转为 / 扩展为 / 截断为 / 检查转为 显式转换");
    }
}

void Sema::collectExprReads(const Expr* e, std::vector<std::string>& out) const {
    if (!e) return;
    switch (e->kind) {
        case Expr::Kind::Ident:
            out.push_back(static_cast<const IdentExpr*>(e)->name);
            break;
        case Expr::Kind::Unary: {
            auto* u = static_cast<const UnaryExpr*>(e);
            collectExprReads(u->operand.get(), out);
            break;
        }
        case Expr::Kind::Binary: {
            auto* b = static_cast<const BinaryExpr*>(e);
            collectExprReads(b->left.get(), out);
            collectExprReads(b->right.get(), out);
            break;
        }
        case Expr::Kind::Assign: {
            auto* a = static_cast<const AssignExpr*>(e);
            // 只读右侧，左侧若为索引则索引表达式算读
            if (a->target && a->target->kind == Expr::Kind::Index) {
                auto* ix = static_cast<const IndexExpr*>(a->target.get());
                collectExprReads(ix->index.get(), out);
                collectExprReads(ix->start.get(), out);
                collectExprReads(ix->end.get(), out);
            }
            collectExprReads(a->value.get(), out);
            break;
        }
        case Expr::Kind::Call: {
            auto* c = static_cast<const CallExpr*>(e);
            for (const auto& a : c->args) collectExprReads(a.get(), out);
            break;
        }
        case Expr::Kind::MethodCall: {
            auto* m = static_cast<const MethodCallExpr*>(e);
            collectExprReads(m->receiver.get(), out);
            for (const auto& a : m->args) collectExprReads(a.get(), out);
            break;
        }
        case Expr::Kind::Field: {
            auto* f = static_cast<const FieldExpr*>(e);
            collectExprReads(f->object.get(), out);
            break;
        }
        case Expr::Kind::Index: {
            auto* ix = static_cast<const IndexExpr*>(e);
            collectExprReads(ix->object.get(), out);
            collectExprReads(ix->index.get(), out);
            collectExprReads(ix->start.get(), out);
            collectExprReads(ix->end.get(), out);
            break;
        }
        case Expr::Kind::StructLit: {
            auto* s = static_cast<const StructLitExpr*>(e);
            for (const auto& v : s->fieldValues) collectExprReads(v.get(), out);
            break;
        }
        case Expr::Kind::ListLit: {
            auto* l = static_cast<const ListLitExpr*>(e);
            for (const auto& el : l->elements) collectExprReads(el.get(), out);
            break;
        }
        case Expr::Kind::MapLit: {
            auto* m = static_cast<const MapLitExpr*>(e);
            for (const auto& kv : m->entries) {
                collectExprReads(kv.first.get(), out);
                collectExprReads(kv.second.get(), out);
            }
            break;
        }
        case Expr::Kind::Block: {
            auto* b = static_cast<const BlockExpr*>(e);
            for (const auto& s : b->stmts) {
                if (s->kind == Stmt::Kind::Expr) {
                    auto* es = static_cast<const ExprStmt*>(s.get());
                    collectExprReads(es->expr.get(), out);
                } else if (s->kind == Stmt::Kind::Let) {
                    auto* ls = static_cast<const LetStmt*>(s.get());
                    collectExprReads(ls->init.get(), out);
                } else if (s->kind == Stmt::Kind::Return) {
                    auto* rs = static_cast<const ReturnStmt*>(s.get());
                    collectExprReads(rs->value.get(), out);
                }
            }
            collectExprReads(b->tail.get(), out);
            break;
        }
        case Expr::Kind::If: {
            auto* i = static_cast<const IfExpr*>(e);
            collectExprReads(i->cond.get(), out);
            collectExprReads(i->thenBranch.get(), out);
            collectExprReads(i->elseBranch.get(), out);
            break;
        }
        case Expr::Kind::Match: {
            auto* m = static_cast<const MatchExpr*>(e);
            collectExprReads(m->scrutinee.get(), out);
            for (const auto& arm : m->arms) {
                collectExprReads(arm.guard.get(), out);
                collectExprReads(arm.body.get(), out);
            }
            break;
        }
        case Expr::Kind::Closure: {
            auto* c = static_cast<const ClosureExpr*>(e);
            collectExprReads(c->body.get(), out);
            break;
        }
        case Expr::Kind::Try: {
            collectExprReads(static_cast<const TryExpr*>(e)->operand.get(), out);
            break;
        }
        case Expr::Kind::Cast: {
            collectExprReads(static_cast<const CastExpr*>(e)->operand.get(), out);
            break;
        }
        case Expr::Kind::FormatStr: {
            auto* f = static_cast<const FormatStrExpr*>(e);
            for (const auto& p : f->parts) if (p.isExpr) collectExprReads(p.expr.get(), out);
            break;
        }
        case Expr::Kind::Range: {
            auto* r = static_cast<const RangeExpr*>(e);
            collectExprReads(r->start.get(), out);
            collectExprReads(r->end.get(), out);
            break;
        }
        default: break;
    }
}

void Sema::checkReadWriteConflict(const std::vector<ExprPtr>& args, SourceLoc loc) {
    // 禁止同一次调用中既读取又写入同一个变量，例如 f(x, x = 2)
    std::set<std::string> assigned;
    for (const auto& a : args) {
        if (!a) continue;
        if (a->kind == Expr::Kind::Assign) {
            auto* as = static_cast<const AssignExpr*>(a.get());
            if (as->target && as->target->kind == Expr::Kind::Ident)
                assigned.insert(static_cast<const IdentExpr*>(as->target.get())->name);
        }
    }
    if (assigned.empty()) return;
    std::vector<std::string> reads;
    for (const auto& a : args) collectExprReads(a.get(), reads);
    for (const auto& r : reads) {
        if (assigned.count(r)) {
            diag_.error("李E3009", loc,
                        "同一调用中变量 '" + r + "' 同时被读取与赋值",
                        "请先将赋值移到调用语句之前，或将读取结果保存到临时变量");
            return;
        }
    }
}

SType Sema::checkExpr(Expr* e) {
    SourceLoc loc = e ? e->loc : SourceLoc{};
    if (!e) return makeType(SK::Unit);
    switch (e->kind) {
        case Expr::Kind::IntLit: {
            SType t = makeType(SK::Int);
            t.literalInt = true;
            return t;
        }
        case Expr::Kind::FloatLit: return makeType(SK::Float);
        case Expr::Kind::BoolLit: return makeType(SK::Bool);
        case Expr::Kind::CharLit: return makeType(SK::Char);
        case Expr::Kind::TextLit: return makeType(SK::Text);
        case Expr::Kind::FormatStr: {
            auto* f = static_cast<FormatStrExpr*>(e);
            for (auto& p : f->parts) {
                if (p.isExpr) checkExpr(p.expr.get());
            }
            return makeType(SK::Text);
        }
        case Expr::Kind::Ident: {
            auto* id = static_cast<IdentExpr*>(e);
            if (VarInfo* v = lookupVar(id->name)) {
                v->used = true;
                return v->type;
            }
            auto fs = fnSigs.find(id->name);
            if (fs != fnSigs.end()) return fs->second;
            auto names = visibleNames();
            auto sug = suggestNames(id->name, names);
            if (!sug.empty()) {
                diag_.error("李E3001", loc, "未定义的标识符 '" + id->name + "'",
                            "你是否想写 '" + sug[0] + "'？");
            } else {
                diag_.error("李E3001", loc, "未定义的标识符 '" + id->name + "'");
            }
            return makeType(SK::Unknown);
        }
        case Expr::Kind::NoneLit: return optionOf(makeType(SK::Unknown));
        case Expr::Kind::Unary: {
            auto* u = static_cast<UnaryExpr*>(e);
            SType t = checkExpr(u->operand.get());
            if (u->op == UnaryOp::Not) {
                if (t.kind != SK::Bool && t.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "'!' 只能作用于 布尔 类型，实际为 " + typeToString(t));
                return makeType(SK::Bool);
            }
            if (u->op == UnaryOp::Neg) {
                if (t.kind != SK::Int && t.kind != SK::Float && t.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "一元 '-' 只能作用于数值类型，实际为 " + typeToString(t));
                if (t.kind == SK::Unknown) return t;
                SType r = t;
                r.literalInt = false;
                return r;
            }
            if (t.kind != SK::Int && t.kind != SK::Unknown)
                diag_.error("李E3006", loc, "'~' 只能作用于 整数 类型，实际为 " + typeToString(t));
            return makeType(SK::Int);
        }
        case Expr::Kind::Binary: {
            auto* b = static_cast<BinaryExpr*>(e);
            SType lt = checkExpr(b->left.get());
            SType rt = checkExpr(b->right.get());
            if (b->op == BinOp::And || b->op == BinOp::Or) {
                if (lt.kind != SK::Bool && lt.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "逻辑运算要求 布尔 类型，左侧为 " + typeToString(lt));
                if (rt.kind != SK::Bool && rt.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "逻辑运算要求 布尔 类型，右侧为 " + typeToString(rt));
                return makeType(SK::Bool);
            }
            if (b->op == BinOp::Eq || b->op == BinOp::Ne) {
                if (!assignable(lt, rt) && !assignable(rt, lt)) {
                    diag_.error("李E3006", loc, "无法比较 " + typeToString(lt) + " 与 " + typeToString(rt));
                }
                return makeType(SK::Bool);
            }
            if (b->op == BinOp::Lt || b->op == BinOp::Le || b->op == BinOp::Gt || b->op == BinOp::Ge) {
                bool ok = lt.kind == SK::Unknown || rt.kind == SK::Unknown ||
                          (lt.kind == rt.kind && (lt.kind == SK::Int || lt.kind == SK::Float ||
                                                   lt.kind == SK::Text || lt.kind == SK::Char || lt.kind == SK::Bool));
                if (!ok) {
                    diag_.error("李E3006", loc, "无法比较 " + typeToString(lt) + " 与 " + typeToString(rt));
                }
                return makeType(SK::Bool);
            }
            if (b->op == BinOp::Add && (lt.kind == SK::Text || rt.kind == SK::Text)) {
                if (lt.kind != SK::Text && lt.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "文本拼接要求两侧均为 文本 类型");
                if (rt.kind != SK::Text && rt.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "文本拼接要求两侧均为 文本 类型");
                return makeType(SK::Text);
            }
            if (b->op == BinOp::BitAnd || b->op == BinOp::BitOr || b->op == BinOp::BitXor ||
                b->op == BinOp::Shl || b->op == BinOp::Shr || b->op == BinOp::Mod) {
                if (lt.kind != SK::Int && lt.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "位运算要求 整数 类型，左侧为 " + typeToString(lt));
                if (rt.kind != SK::Int && rt.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "位运算要求 整数 类型，右侧为 " + typeToString(rt));
                return makeType(SK::Int);
            }
            // 算术 + - * /
            if (lt.kind == SK::Float || rt.kind == SK::Float) {
                bool lok = lt.kind == SK::Float || (lt.kind == SK::Int && lt.literalInt) || lt.kind == SK::Unknown;
                bool rok = rt.kind == SK::Float || (rt.kind == SK::Int && rt.literalInt) || rt.kind == SK::Unknown;
                if (!lok || !rok) {
                    diag_.error("李E3006", loc,
                                "整数与浮点不能直接进行算术运算，请使用 '转为' 显式转换",
                                "例如：a 转为 浮点64");
                }
                return makeType(SK::Float);
            }
            if (lt.kind == SK::Int || rt.kind == SK::Int) {
                bool lok = lt.kind == SK::Int || lt.kind == SK::Unknown;
                bool rok = rt.kind == SK::Int || rt.kind == SK::Unknown;
                if (!lok || !rok) {
                    diag_.error("李E3006", loc,
                                "算术运算两侧类型不一致：" + typeToString(lt) + " 与 " + typeToString(rt));
                }
                return makeType(SK::Int);
            }
            if (lt.kind == SK::Unknown || rt.kind == SK::Unknown) return makeType(SK::Unknown);
            diag_.error("李E3006", loc,
                        "算术运算两侧类型不一致：" + typeToString(lt) + " 与 " + typeToString(rt));
            return makeType(SK::Unknown);
        }
        case Expr::Kind::Assign: {
            auto* a = static_cast<AssignExpr*>(e);
            if (a->value && a->value->kind == Expr::Kind::Assign) {
                diag_.error("李E3008", loc, "赋值表达式不产生值，不能写成连续赋值",
                            "请拆分为两条赋值语句，例如：a = 3; b = 3");
            }
            SType targetType = makeType(SK::Unknown);
            Expr* target = a->target.get();
            if (target && target->kind == Expr::Kind::Ident) {
                auto* id = static_cast<IdentExpr*>(target);
                VarInfo* v = lookupVar(id->name);
                if (!v) {
                    auto names = visibleNames();
                    auto sug = suggestNames(id->name, names);
                    diag_.error("李E3001", id->loc, "未定义的标识符 '" + id->name + "'",
                                sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                } else {
                    v->used = true;
                    targetType = v->type;
                    if (!v->mutable_) {
                        if (v->isConst)
                            diag_.error("李E3002", id->loc,
                                        "不能给常量 '" + id->name + "' 赋值");
                        else
                            diag_.error("李E3002", id->loc,
                                        "不能给不可变绑定 '" + id->name + "' 赋值",
                                        "声明时使用 '设 可变 " + id->name + " = ...'");
                    }
                }
            } else if (target && (target->kind == Expr::Kind::Field || target->kind == Expr::Kind::Index)) {
                // 检查根绑定是否可变
                Expr* root = target;
                while (root && (root->kind == Expr::Kind::Field || root->kind == Expr::Kind::Index)) {
                    if (root->kind == Expr::Kind::Field) root = static_cast<FieldExpr*>(root)->object.get();
                    else root = static_cast<IndexExpr*>(root)->object.get();
                }
                if (root && root->kind == Expr::Kind::Ident) {
                    auto* id = static_cast<IdentExpr*>(root);
                    if (VarInfo* v = lookupVar(id->name)) {
                        if (!v->mutable_) {
                            diag_.error("李E3002", loc,
                                        "'" + id->name + "' 是不可变绑定，不能修改其字段或元素",
                                        "声明时使用 '设 可变 " + id->name + " = ...'");
                        }
                    }
                }
                targetType = checkExpr(target);
            } else {
                diag_.error("李E3008", loc, "赋值左侧必须是变量、字段或索引表达式");
            }
            SType vt = checkExpr(a->value.get());
            if (a->op == AssignOp::Assign) {
                if (targetType.kind != SK::Unknown && vt.kind != SK::Unknown)
                    expectAssignable(targetType, vt, loc, "赋值");
            } else {
                // 复合赋值要求右侧与目标兼容
                if (a->op == AssignOp::Add && targetType.kind == SK::Text) {
                    if (vt.kind != SK::Text && vt.kind != SK::Unknown)
                        diag_.error("李E3006", loc, "文本 '+=' 要求右侧为 文本");
                } else if ((targetType.kind == SK::Int || targetType.kind == SK::Float) &&
                           (vt.kind == SK::Int || vt.kind == SK::Float || vt.kind == SK::Unknown)) {
                    if (targetType.kind == SK::Int && vt.kind == SK::Float)
                        diag_.error("李E3006", loc, "整数变量不能用浮点值进行复合赋值");
                } else if (targetType.kind != SK::Unknown && vt.kind != SK::Unknown) {
                    diag_.error("李E3006", loc, "复合赋值两侧类型不兼容：" + typeToString(targetType) +
                                              " 与 " + typeToString(vt));
                }
            }
            return makeType(SK::Unit);
        }
        case Expr::Kind::Call:
            return checkCall(static_cast<CallExpr*>(e));
        case Expr::Kind::MethodCall:
            return checkMethodCall(static_cast<MethodCallExpr*>(e));
        case Expr::Kind::Field: {
            auto* f = static_cast<FieldExpr*>(e);
            // 静态枚举单位变体构造：枚举名.变体
            if (f->object && f->object->kind == Expr::Kind::Ident) {
                auto* id = static_cast<IdentExpr*>(f->object.get());
                auto td = typeDecls.find(id->name);
                if (td != typeDecls.end() && td->second.kind == SK::Enum) {
                    auto vit = enumVariants_.find(id->name);
                    if (vit != enumVariants_.end()) {
                        auto vr = vit->second.find(f->field);
                        if (vr != vit->second.end()) {
                            if (!vr->second.empty()) {
                                diag_.error("李E3006", f->fieldLoc,
                                            "枚举变体 '" + id->name + "." + f->field + "' 需要 " +
                                            std::to_string(vr->second.size()) + " 个参数，请使用调用语法");
                            }
                            return td->second;
                        }
                        std::vector<std::string> names;
                        for (const auto& kv : vit->second) names.push_back(kv.first);
                        auto sug = suggestNames(f->field, names);
                        diag_.error("李E3016", f->fieldLoc,
                                    "枚举 '" + id->name + "' 没有变体 '" + f->field + "'",
                                    sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                        return td->second;
                    }
                }
            }
            SType objT = checkExpr(f->object.get());
            if (objT.kind == SK::Box && !objT.args.empty()) objT = objT.args[0];
            if (objT.kind == SK::Struct) {
                auto& fields = structFields_[objT.name];
                auto it = fields.find(f->field);
                if (it != fields.end()) return it->second;
                std::vector<std::string> names;
                for (const auto& kv : fields) names.push_back(kv.first);
                auto sug = suggestNames(f->field, names);
                diag_.error("李E3010", f->fieldLoc,
                            "结构 '" + objT.name + "' 没有字段 '" + f->field + "'",
                            sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                return makeType(SK::Unknown);
            }
            if (objT.kind == SK::Unknown || objT.kind == SK::Dynamic) return makeType(SK::Unknown);
            diag_.error("李E3010", f->fieldLoc,
                        "类型 " + typeToString(objT) + " 不支持字段访问 '" + f->field + "'");
            return makeType(SK::Unknown);
        }
        case Expr::Kind::Index: {
            auto* ix = static_cast<IndexExpr*>(e);
            SType objT = checkExpr(ix->object.get());
            if (objT.kind == SK::Box && !objT.args.empty()) objT = objT.args[0];
            SType startT, endT;
            if (ix->isRange) {
                if (ix->start) {
                    startT = checkExpr(ix->start.get());
                    if (startT.kind != SK::Int && startT.kind != SK::Unknown)
                        diag_.error("李E3006", ix->start->loc, "切片起点必须为 整数");
                }
                if (ix->end) {
                    endT = checkExpr(ix->end.get());
                    if (endT.kind != SK::Int && endT.kind != SK::Unknown)
                        diag_.error("李E3006", ix->end->loc, "切片终点必须为 整数");
                }
                if (objT.kind == SK::Text) return makeType(SK::Text);
                if (objT.kind == SK::List) return objT;
                if (objT.kind == SK::Unknown) return makeType(SK::Unknown);
                if (objT.kind == SK::Map) return makeType(SK::Unknown);
                diag_.error("李E3006", loc, "只有 列表、文本 与 映射 支持切片");
                return makeType(SK::Unknown);
            }
            SType idxT = checkExpr(ix->index.get());
            if (objT.kind == SK::List) {
                if (idxT.kind != SK::Int && idxT.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "列表索引必须为 整数");
                return objT.args.empty() ? makeType(SK::Unknown) : objT.args[0];
            }
            if (objT.kind == SK::Text) {
                if (idxT.kind != SK::Int && idxT.kind != SK::Unknown)
                    diag_.error("李E3006", loc, "文本索引必须为 整数");
                return makeType(SK::Char);
            }
            if (objT.kind == SK::Map) {
                if (objT.args.size() >= 2 && !assignable(objT.args[0], idxT))
                    diag_.error("李E3006", loc, "映射键类型不匹配：期望 " + typeToString(objT.args[0]) +
                                              "，实际为 " + typeToString(idxT));
                return objT.args.size() >= 2 ? objT.args[1] : makeType(SK::Unknown);
            }
            if (objT.kind == SK::Unknown) return makeType(SK::Unknown);
            diag_.error("李E3006", loc, "类型 " + typeToString(objT) + " 不支持索引访问");
            return makeType(SK::Unknown);
        }
        case Expr::Kind::StructLit: {
            auto* s = static_cast<StructLitExpr*>(e);
            auto td = typeDecls.find(s->typeName);
            if (td == typeDecls.end() || td->second.kind != SK::Struct) {
                std::vector<std::string> names;
                for (const auto& kv : structDecls_) names.push_back(kv.first);
                auto sug = suggestNames(s->typeName, names);
                diag_.error("李E3012", s->typeLoc,
                            "未知的结构体类型 '" + s->typeName + "'",
                            sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                for (auto& v : s->fieldValues) checkExpr(v.get());
                return makeType(SK::Unknown);
            }
            auto& fields = structFields_[s->typeName];
            std::set<std::string> seen;
            for (size_t i = 0; i < s->fieldValues.size(); ++i) {
                const std::string& fname = s->fieldNames[i].first;
                SourceLoc floc = s->fieldNames[i].second;
                SType vt = checkExpr(s->fieldValues[i].get());
                if (seen.count(fname)) {
                    diag_.error("李E3012", floc, "结构体字面量中字段 '" + fname + "' 重复出现");
                    continue;
                }
                seen.insert(fname);
                auto it = fields.find(fname);
                if (it == fields.end()) {
                    std::vector<std::string> names;
                    for (const auto& kv : fields) names.push_back(kv.first);
                    auto sug = suggestNames(fname, names);
                    diag_.error("李E3012", floc,
                                "结构 '" + s->typeName + "' 没有字段 '" + fname + "'",
                                sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                    continue;
                }
                expectAssignable(it->second, vt, floc, "字段 '" + fname + "'");
            }
            std::vector<std::string> missing;
            for (const auto& kv : fields) {
                if (!seen.count(kv.first)) missing.push_back(kv.first);
            }
            if (!missing.empty()) {
                diag_.error("李E3012", s->loc,
                            "结构体字面量 '" + s->typeName + "' 缺少字段：" + joinNames(missing),
                            "请补全所有字段");
            }
            return td->second;
        }
        case Expr::Kind::ListLit: {
            auto* l = static_cast<ListLitExpr*>(e);
            SType elem = makeType(SK::Unknown);
            for (const auto& el : l->elements) {
                SType t = checkExpr(el.get());
                if (elem.kind == SK::Unknown) elem = t;
                else {
                    SType u = unify(elem, t);
                    if (u.kind == SK::Unknown && elem.kind != SK::Unknown && t.kind != SK::Unknown) {
                        diag_.error("李E3006", el->loc,
                                    "列表元素类型不一致：已有 " + typeToString(elem) +
                                    "，当前为 " + typeToString(t));
                    } else {
                        elem = u;
                    }
                }
            }
            return listOf(elem);
        }
        case Expr::Kind::MapLit: {
            auto* m = static_cast<MapLitExpr*>(e);
            SType kt = makeType(SK::Unknown), vt = makeType(SK::Unknown);
            for (const auto& kv : m->entries) {
                SType k = checkExpr(kv.first.get());
                SType v = checkExpr(kv.second.get());
                kt = unify(kt, k);
                vt = unify(vt, v);
            }
            SType mt = makeType(SK::Map);
            mt.args = {kt, vt};
            return mt;
        }
        case Expr::Kind::Block:
            return checkBlock(static_cast<BlockExpr*>(e), true);
        case Expr::Kind::If: {
            auto* i = static_cast<IfExpr*>(e);
            SType ct = checkExpr(i->cond.get());
            if (ct.kind != SK::Bool && ct.kind != SK::Unknown)
                diag_.error("李E3005", i->cond->loc,
                            "条件表达式必须为 布尔 类型，实际为 " + typeToString(ct));
            SType tt = checkExpr(i->thenBranch.get());
            if (!i->elseBranch) return makeType(SK::Unit);
            SType et = checkExpr(i->elseBranch.get());
            SType u = unify(tt, et);
            if (u.kind == SK::Unknown && tt.kind != SK::Unknown && et.kind != SK::Unknown) {
                diag_.error("李E3006", loc,
                            "如果/否则 分支类型不一致：" + typeToString(tt) + " 与 " + typeToString(et));
            }
            return u;
        }
        case Expr::Kind::Match: {
            auto* m = static_cast<MatchExpr*>(e);
            SType st = checkExpr(m->scrutinee.get());
            SType result = makeType(SK::Unknown);
            bool first = true;
            for (auto& arm : m->arms) {
                pushScope(arm.loc);
                SType bst = checkPattern(arm.pattern.get(), st);
                if (bst.kind != SK::Unknown && st.kind != SK::Unknown && !assignable(st, bst) &&
                    !assignable(bst, st)) {
                    // 模式类型已经由 checkPattern 检查，此处不再重复报错
                }
                if (arm.guard) {
                    SType gt = checkExpr(arm.guard.get());
                    if (gt.kind != SK::Bool && gt.kind != SK::Unknown)
                        diag_.error("李E3005", arm.guard->loc,
                                    "匹配守卫必须为 布尔 类型，实际为 " + typeToString(gt));
                }
                SType bt = checkExpr(arm.body.get());
                popScope();
                if (first) { result = bt; first = false; }
                else {
                    SType u = unify(result, bt);
                    if (u.kind == SK::Unknown && result.kind != SK::Unknown && bt.kind != SK::Unknown) {
                        diag_.error("李E3006", arm.loc,
                                    "匹配分支类型不一致：" + typeToString(result) + " 与 " + typeToString(bt));
                    } else {
                        result = u;
                    }
                }
            }
            checkExhaustive(m, st);
            return first ? makeType(SK::Unit) : result;
        }
        case Expr::Kind::Closure: {
            auto* c = static_cast<ClosureExpr*>(e);
            FnContext ctx;
            ctx.name = "<闭包>";
            ctx.returnType = c->retType ? resolveType(c->retType.get()) : makeType(SK::Unknown);
            ctx.loopDepth = 0;
            pushScope(loc);
            SType ft = makeType(SK::Fn);
            for (const auto& p : c->params) {
                SType pt = p.type ? resolveType(p.type.get()) : makeType(SK::Unknown);
                VarInfo info;
                info.type = pt;
                info.loc = p.loc;
                info.used = true; // 闭包参数是否使用由函数体检查，这里简化处理
                declareVar(p.name, info, p.loc);
                ft.args.push_back(pt);
            }
            fnStack_.push_back(ctx);
            SType bodyT = checkExpr(c->body.get());
            if (c->retType) expectAssignable(ctx.returnType, bodyT, loc, "闭包返回值");
            fnStack_.pop_back();
            popScope();
            ft.ret = std::make_shared<SType>(c->retType ? ctx.returnType : bodyT);
            return ft;
        }
        case Expr::Kind::Try: {
            auto* tr = static_cast<TryExpr*>(e);
            SType t = checkExpr(tr->operand.get());
            auto checkReturnKind = [&](SK expectedKind) {
                if (fnStack_.empty()) {
                    diag_.error("李E3014", loc, "'?' 只能出现在函数或闭包内部");
                    return;
                }
                SK rk = fnStack_.back().returnType.kind;
                if (rk != SK::Unknown && rk != expectedKind) {
                    diag_.error("李E3014", loc,
                                "'?' 要求所在函数的返回类型为 " + std::string(expectedKind == SK::Option ? "选项" : "结果") +
                                "，实际为 " + typeToString(fnStack_.back().returnType),
                                "结果 与 选项 的错误传播不能混用");
                }
            };
            if (t.kind == SK::Option) {
                checkReturnKind(SK::Option);
                return t.args.empty() ? makeType(SK::Unknown) : t.args[0];
            }
            if (t.kind == SK::Result) {
                checkReturnKind(SK::Result);
                return t.args.empty() ? makeType(SK::Unknown) : t.args[0];
            }
            if (t.kind == SK::Unknown) return t;
            diag_.error("李E3014", loc, "'?' 只能作用于 选项 或 结果 类型，实际为 " + typeToString(t));
            return makeType(SK::Unknown);
        }
        case Expr::Kind::Cast: {
            auto* c = static_cast<CastExpr*>(e);
            SType from = checkExpr(c->operand.get());
            SType to = resolveType(c->targetType.get());
            if (from.kind != SK::Unknown && to.kind != SK::Unknown) {
                bool numeric = (from.kind == SK::Int || from.kind == SK::Float || from.kind == SK::Char) &&
                               (to.kind == SK::Int || to.kind == SK::Float || to.kind == SK::Char);
                bool textCast = (from.kind == SK::Text && to.kind == SK::Text) ||
                                (from.kind == SK::Char && to.kind == SK::Text) ||
                                (from.kind == SK::Text && to.kind == SK::Char) ||
                                ((from.kind == SK::Int || from.kind == SK::Float) && to.kind == SK::Text) ||
                                (from.kind == SK::Text && (to.kind == SK::Int || to.kind == SK::Float));
                if (!numeric && !textCast) {
                    diag_.error("李E3006", loc,
                                "不支持从 " + typeToString(from) + " 到 " + typeToString(to) + " 的类型转换");
                }
            }
            // 尝试转换失败不触发运行时错误，而是返回 结果<T, 文本>
            if (c->castKind == CastKind::Try) return resultOf(to, makeType(SK::Text));
            return to;
        }
        case Expr::Kind::Range: {
            auto* r = static_cast<const RangeExpr*>(e);
            checkExpr(r->start.get());
            checkExpr(r->end.get());
            diag_.error("李E3019", loc, "范围表达式只能直接用于索引/切片，例如 s[1..4]");
            return makeType(SK::Unknown);
        }
    }
    return makeType(SK::Unknown);
}

SType Sema::checkPattern(Pattern* p, const SType& scrutinee) {
    if (!p) return scrutinee;
    switch (p->kind) {
        case Pattern::Kind::Wildcard:
            return scrutinee;
        case Pattern::Kind::Binding: {
            // 无负载的枚举变体允许省略枚举名与括号，例如 点状；若与当前匹配的枚举变体重名则按变体模式处理
            if (scrutinee.kind == SK::Enum) {
                auto vit = enumVariants_.find(scrutinee.name);
                if (vit != enumVariants_.end() && vit->second.count(p->name)) {
                    p->kind = Pattern::Kind::Variant;
                    p->enumName = scrutinee.name;
                    return checkPattern(p, scrutinee);
                }
            }
            VarInfo info;
            info.type = scrutinee;
            info.loc = p->loc;
            declareVar(p->name, info, p->loc);
            if (p->inner) checkPattern(p->inner.get(), scrutinee);
            return scrutinee;
        }
        case Pattern::Kind::Literal: {
            SType lt = checkExpr(p->literal.get());
            if (scrutinee.kind != SK::Unknown && !assignable(scrutinee, lt) && !assignable(lt, scrutinee)) {
                diag_.error("李E3006", p->loc,
                            "字面量模式类型不匹配：匹配对象为 " + typeToString(scrutinee) +
                            "，模式为 " + typeToString(lt));
            }
            return scrutinee;
        }
        case Pattern::Kind::Variant: {
            std::string enumName = p->enumName;
            if (scrutinee.kind == SK::Enum) {
                if (!enumName.empty() && enumName != scrutinee.name) {
                    diag_.error("李E3016", p->loc,
                                "模式限定枚举 '" + enumName + "' 与匹配对象类型 '" + scrutinee.name + "' 不一致");
                    return scrutinee;
                }
                enumName = scrutinee.name;
            }
            if (enumName.empty()) {
                if (p->name == "成功" || p->name == "失败") enumName = "结果";
                else if (p->name == "有" || p->name == "无") enumName = "选项";
                else {
                    for (const auto& kv : enumVariants_) {
                        if (kv.second.count(p->name)) { enumName = kv.first; break; }
                    }
                }
            }
            if (enumName.empty() || !enumVariants_.count(enumName)) {
                std::vector<std::string> names;
                for (const auto& kv : enumVariants_) names.push_back(kv.first);
                auto sug = suggestNames(p->name, names);
                diag_.error("李E3016", p->loc,
                            "无法解析枚举变体 '" + p->name + "'",
                            sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                for (auto& sp : p->sub) checkPattern(sp.get(), makeType(SK::Unknown));
                return scrutinee;
            }
            auto& variants = enumVariants_[enumName];
            auto it = variants.find(p->name);
            if (it == variants.end()) {
                std::vector<std::string> names;
                for (const auto& kv : variants) names.push_back(kv.first);
                auto sug = suggestNames(p->name, names);
                diag_.error("李E3016", p->loc,
                            "枚举 '" + enumName + "' 没有变体 '" + p->name + "'",
                            sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                for (auto& sp : p->sub) checkPattern(sp.get(), makeType(SK::Unknown));
                return scrutinee;
            }
            const auto& fieldTypes = it->second;
            if (p->sub.size() != fieldTypes.size()) {
                diag_.error("李E3016", p->loc,
                            "变体 '" + p->name + "' 需要 " + std::to_string(fieldTypes.size()) +
                            " 个子模式，实际提供了 " + std::to_string(p->sub.size()) + " 个");
            }
            for (size_t i = 0; i < p->sub.size(); ++i) {
                SType ft = i < fieldTypes.size() ? fieldTypes[i] : makeType(SK::Unknown);
                checkPattern(p->sub[i].get(), ft);
            }
            return scrutinee;
        }
        case Pattern::Kind::Struct: {
            auto td = typeDecls.find(p->name);
            if (td == typeDecls.end() || td->second.kind != SK::Struct) {
                std::vector<std::string> names;
                for (const auto& kv : structDecls_) names.push_back(kv.first);
                auto sug = suggestNames(p->name, names);
                diag_.error("李E3012", p->loc,
                            "未知的结构体类型 '" + p->name + "'",
                            sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                for (auto& f : p->fields) checkPattern(f.second.get(), makeType(SK::Unknown));
                return scrutinee;
            }
            if (scrutinee.kind == SK::Struct && scrutinee.name != p->name) {
                diag_.error("李E3012", p->loc,
                            "结构体模式 '" + p->name + "' 与匹配对象类型 '" + scrutinee.name + "' 不一致");
            }
            auto& fields = structFields_[p->name];
            std::set<std::string> seen;
            for (auto& f : p->fields) {
                auto fit = fields.find(f.first);
                if (fit == fields.end()) {
                    std::vector<std::string> names;
                    for (const auto& kv : fields) names.push_back(kv.first);
                    auto sug = suggestNames(f.first, names);
                    diag_.error("李E3010", p->loc,
                                "结构 '" + p->name + "' 没有字段 '" + f.first + "'",
                                sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                    checkPattern(f.second.get(), makeType(SK::Unknown));
                    continue;
                }
                seen.insert(f.first);
                checkPattern(f.second.get(), fit->second);
            }
            if (!p->hasRest) {
                std::vector<std::string> missing;
                for (const auto& kv : fields) if (!seen.count(kv.first)) missing.push_back(kv.first);
                if (!missing.empty()) {
                    diag_.error("李E3012", p->loc,
                                "结构体模式 '" + p->name + "' 缺少字段：" + joinNames(missing),
                                "可使用 '..' 忽略其余字段");
                }
            }
            return scrutinee;
        }
        case Pattern::Kind::Or: {
            for (auto& sp : p->sub) checkPattern(sp.get(), scrutinee);
            return scrutinee;
        }
    }
    return scrutinee;
}

void Sema::collectPatternVariants(const Pattern* p, const std::string& enumName,
                                  std::vector<std::string>& covered, bool& catchAll) const {
    if (!p) return;
    switch (p->kind) {
        case Pattern::Kind::Wildcard:
            catchAll = true;
            break;
        case Pattern::Kind::Binding:
            if (p->inner) collectPatternVariants(p->inner.get(), enumName, covered, catchAll);
            else catchAll = true;
            break;
        case Pattern::Kind::Variant: {
            std::string en = p->enumName;
            if (en.empty()) {
                if (p->name == "成功" || p->name == "失败") en = "结果";
                else if (p->name == "有" || p->name == "无") en = "选项";
                else {
                    for (const auto& kv : enumVariants_) {
                        if (kv.second.count(p->name)) { en = kv.first; break; }
                    }
                }
            }
            if (en == enumName) covered.push_back(p->name);
            break;
        }
        case Pattern::Kind::Or:
            for (const auto& sp : p->sub) collectPatternVariants(sp.get(), enumName, covered, catchAll);
            break;
        default:
            break;
    }
}

void Sema::checkExhaustive(MatchExpr* m, const SType& scrutinee) {
    if (scrutinee.kind != SK::Enum) return;
    auto vit = enumVariantOrder_.find(scrutinee.name);
    if (vit == enumVariantOrder_.end()) return;
    std::vector<std::string> covered;
    bool catchAll = false;
    for (const auto& arm : m->arms) {
        // 带守卫的分支不算穷尽，也不提供覆盖信息
        if (arm.guard) continue;
        collectPatternVariants(arm.pattern.get(), scrutinee.name, covered, catchAll);
        if (catchAll) return;
    }
    std::vector<std::string> missing;
    for (const auto& v : vit->second) {
        if (std::find(covered.begin(), covered.end(), v) == covered.end()) missing.push_back(v);
    }
    if (!missing.empty()) {
        diag_.error("李E3015", m->loc,
                    "匹配表达式未穷尽枚举 '" + scrutinee.name + "'，缺少变体：" + joinNames(missing),
                    "请补全所有变体分支，或添加 '_' 通配分支");
    }
}

SType Sema::checkBlock(BlockExpr* blk, bool createScope) {
    if (!blk) return makeType(SK::Unit);
    if (createScope) pushScope(blk->loc);
    for (auto& st : blk->stmts) checkStmt(st.get());
    SType tailT = blk->tail ? checkExpr(blk->tail.get()) : makeType(SK::Unit);
    if (createScope) popScope();
    return tailT;
}

void Sema::checkStmt(Stmt* st) {
    if (!st) return;
    switch (st->kind) {
        case Stmt::Kind::Let: {
            auto* ls = static_cast<LetStmt*>(st);
            SType annT;
            bool hasAnn = ls->type != nullptr;
            if (hasAnn) annT = resolveType(ls->type.get());
            SType initT;
            bool hasInit = ls->init != nullptr;
            if (hasInit) initT = checkExpr(ls->init.get());
            SType varT;
            if (hasAnn && hasInit) {
                expectAssignable(annT, initT, ls->loc, "变量 '" + ls->name + "' 的初始化");
                varT = annT;
            } else if (hasAnn) {
                varT = annT;
            } else if (hasInit) {
                varT = initT;
            } else {
                diag_.error("李E3013", ls->loc,
                            "变量 '" + ls->name + "' 需要类型注解或初始化表达式");
                varT = makeType(SK::Unknown);
            }
            if (ls->isConst && !hasInit) {
                diag_.error("李E3013", ls->loc, "常量 '" + ls->name + "' 必须在声明时初始化");
            }
            if (hasInit && hasAnn && annT.kind == SK::Float && initT.kind == SK::Int && initT.literalInt) {
                varT = annT;
            }
            if (ls->name.empty()) break;
            bool exists = lookupVar(ls->name) != nullptr;
            if (exists && !ls->isShadow) {
                diag_.error("李E3004", ls->loc,
                            "变量 '" + ls->name + "' 与已有绑定重名，遮蔽需显式使用 '设 遮蔽 " + ls->name + " = ...'",
                            "若想声明新变量，请换一个名称或加上 '遮蔽'");
            }
            VarInfo info;
            info.type = varT;
            info.mutable_ = ls->mutable_ && !ls->isConst;
            info.isConst = ls->isConst;
            info.loc = ls->loc;
            declareVar(ls->name, info, ls->loc);
            break;
        }
        case Stmt::Kind::Expr: {
            auto* es = static_cast<ExprStmt*>(st);
            checkExpr(es->expr.get());
            break;
        }
        case Stmt::Kind::Return: {
            auto* rs = static_cast<ReturnStmt*>(st);
            if (fnStack_.empty()) {
                diag_.error("李E3007", rs->loc, "'返回' 只能出现在函数或闭包内部");
                if (rs->value) checkExpr(rs->value.get());
                break;
            }
            FnContext& ctx = fnStack_.back();
            ctx.sawReturn = true;
            SType expected = ctx.returnType;
            if (rs->value) {
                SType vt = checkExpr(rs->value.get());
                if (expected.kind != SK::Unit)
                    expectAssignable(expected, vt, rs->loc, "返回值");
                else if (vt.kind != SK::Unit && vt.kind != SK::Unknown)
                    diag_.error("李E3006", rs->loc,
                                "返回类型为 无 的函数不应返回值 " + typeToString(vt));
            } else {
                if (expected.kind != SK::Unit && expected.kind != SK::Unknown)
                    diag_.error("李E3006", rs->loc,
                                "函数需要返回 " + typeToString(expected) + " 类型的值");
            }
            break;
        }
        case Stmt::Kind::While: {
            auto* ws = static_cast<WhileStmt*>(st);
            SType ct = checkExpr(ws->cond.get());
            if (ct.kind != SK::Bool && ct.kind != SK::Unknown)
                diag_.error("李E3005", ws->cond->loc,
                            "当 循环条件必须为 布尔 类型，实际为 " + typeToString(ct));
            if (!fnStack_.empty()) ++fnStack_.back().loopDepth;
            checkBlock(ws->body.get(), true);
            if (!fnStack_.empty()) --fnStack_.back().loopDepth;
            break;
        }
        case Stmt::Kind::For: {
            auto* fs = static_cast<ForStmt*>(st);
            SType itT = checkExpr(fs->iterable.get());
            SType elem = makeType(SK::Unknown);
            if (itT.kind == SK::List) elem = itT.args.empty() ? makeType(SK::Unknown) : itT.args[0];
            else if (itT.kind == SK::Text) elem = makeType(SK::Char);
            else if (itT.kind == SK::Map) elem = itT.args.empty() ? makeType(SK::Unknown) : itT.args[0];
            else if (itT.kind == SK::Unknown) elem = makeType(SK::Unknown);
            else {
                diag_.error("李E3006", fs->loc,
                            "'对 ... 在 ...' 只能遍历 列表、文本 或 映射，实际为 " + typeToString(itT));
            }
            if (!fnStack_.empty()) ++fnStack_.back().loopDepth;
            pushScope(fs->varLoc);
            VarInfo info;
            info.type = elem;
            info.loc = fs->varLoc;
            declareVar(fs->varName, info, fs->varLoc);
            checkBlock(fs->body.get(), false);
            popScope();
            if (!fnStack_.empty()) --fnStack_.back().loopDepth;
            break;
        }
        case Stmt::Kind::Loop: {
            auto* ls = static_cast<LoopStmt*>(st);
            if (!fnStack_.empty()) ++fnStack_.back().loopDepth;
            checkBlock(ls->body.get(), true);
            if (!fnStack_.empty()) --fnStack_.back().loopDepth;
            break;
        }
        case Stmt::Kind::Break: {
            if (fnStack_.empty() || fnStack_.back().loopDepth <= 0)
                diag_.error("李E3007", st->loc, "'跳出' 只能出现在 循环 / 当 / 对 循环体内");
            break;
        }
        case Stmt::Kind::Continue: {
            if (fnStack_.empty() || fnStack_.back().loopDepth <= 0)
                diag_.error("李E3007", st->loc, "'继续' 只能出现在 循环 / 当 / 对 循环体内");
            break;
        }
    }
}

void Sema::checkBuiltinArity(Builtin b, const std::vector<SType>& args,
                             const std::vector<ExprPtr>& argExprs, SourceLoc loc) {
    (void)args;
    int n = (int)argExprs.size();
    auto err = [&](const std::string& name, int minA, int maxA) {
        if (n < minA || n > maxA) {
            std::string need = minA == maxA ? std::to_string(minA) : std::to_string(minA) + "~" + std::to_string(maxA);
            diag_.error("李E3018", loc,
                        "内置函数 '" + name + "' 需要 " + need + " 个参数，但提供了 " + std::to_string(n) + " 个");
        }
    };
    switch (b) {
        case Builtin::Print: case Builtin::DebugPrint: break;
        case Builtin::Terminate: err("终止", 1, 1); break;
        case Builtin::Assert: err("断言", 1, 2); break;
        case Builtin::ToText: case Builtin::ToDebugText: case Builtin::ParseInt:
        case Builtin::ParseFloat: case Builtin::Abs: case Builtin::Sqrt:
        case Builtin::Floor: case Builtin::Ceil: case Builtin::Len:
        case Builtin::ReadFile: case Builtin::Env: case Builtin::TypeName:
            err("内置函数", 1, 1); break;
        case Builtin::WriteFile: err("写入文件", 2, 2); break;
        case Builtin::Max: case Builtin::Min: err("内置函数", 2, 2); break;
        case Builtin::Args: case Builtin::ClockMs: case Builtin::GcHint:
        case Builtin::GcFull: case Builtin::AllocCount:
            err("内置函数", 0, 0); break;
        case Builtin::RandomInt: err("随机整数", 2, 2); break;
        case Builtin::FormatValue: err("格式化值", 2, 2); break;
        case Builtin::Pow: err("幂", 2, 2); break;
        case Builtin::Round: err("四舍五入", 1, 1); break;
        case Builtin::Log: err("对数", 1, 1); break;
        case Builtin::Exp: err("指数", 1, 1); break;
        case Builtin::Sin: err("正弦", 1, 1); break;
        case Builtin::Cos: err("余弦", 1, 1); break;
        case Builtin::Tan: err("正切", 1, 1); break;
        case Builtin::Join: err("连接", 2, 2); break;
        case Builtin::HexEncode: err("十六进制编码", 1, 1); break;
        case Builtin::HexDecode: err("十六进制解码", 1, 1); break;
        case Builtin::Base64Encode: err("Base64编码", 1, 1); break;
        case Builtin::Base64Decode: err("Base64解码", 1, 1); break;
        case Builtin::ToJson: err("转JSON", 1, 1); break;
        case Builtin::ParseJson: err("解析JSON", 1, 1); break;
        case Builtin::FileExists: err("文件存在", 1, 1); break;
        case Builtin::RemoveFile: err("删除文件", 1, 1); break;
        case Builtin::MakeDir: err("创建目录", 1, 1); break;
        case Builtin::ListDir: err("目录列表", 1, 1); break;
        case Builtin::PathJoin: err("路径拼接", 2, 2); break;
        case Builtin::CurrentDir: err("当前目录", 0, 0); break;
        case Builtin::TimestampSec: err("当前时间戳", 0, 0); break;
        case Builtin::SleepMs: err("休眠毫秒", 1, 1); break;
        case Builtin::RunCommand: err("执行命令", 1, 1); break;
        default: break;
    }
}

SType Sema::builtinReturn(const std::string& name, const std::vector<SType>& args,
                          const std::vector<ExprPtr>& argExprs, SourceLoc loc) {
    Builtin b = Builtin::Print;
    if (!lookupBuiltin(name, b)) return makeType(SK::Unknown);
    checkBuiltinArity(b, args, argExprs, loc);
    switch (b) {
        case Builtin::Print:
        case Builtin::DebugPrint:
        case Builtin::Terminate:
        case Builtin::Assert:
        case Builtin::GcHint:
            return makeType(SK::Unit);
        case Builtin::ToText:
        case Builtin::ToDebugText:
        case Builtin::TypeName:
        case Builtin::FormatValue:
            return makeType(SK::Text);
        case Builtin::ParseInt:
            return resultOf(makeType(SK::Int), makeType(SK::Text));
        case Builtin::ParseFloat:
            return resultOf(makeType(SK::Float), makeType(SK::Text));
        case Builtin::Abs:
            if (!args.empty() && (args[0].kind == SK::Int || args[0].kind == SK::Float)) return args[0];
            return makeType(SK::Unknown);
        case Builtin::Sqrt:
            return makeType(SK::Float);
        case Builtin::Floor:
        case Builtin::Ceil:
            return makeType(SK::Int);
        case Builtin::Max:
        case Builtin::Min:
            if (!args.empty() && args[0].kind != SK::Unknown) return args[0];
            return makeType(SK::Unknown);
        case Builtin::Len:
        case Builtin::AllocCount:
        case Builtin::GcFull:
        case Builtin::ClockMs:
        case Builtin::RandomInt:
            return makeType(SK::Int);
        case Builtin::ReadFile:
            return resultOf(makeType(SK::Text), makeType(SK::Text));
        case Builtin::WriteFile:
            return resultOf(makeType(SK::Unit), makeType(SK::Text));
        case Builtin::Env:
            return optionOf(makeType(SK::Text));
        case Builtin::Args:
            return listOf(makeType(SK::Text));
        case Builtin::Pow: {
            if (args.size() >= 2 && args[0].kind == SK::Int && args[1].kind == SK::Int)
                return makeType(SK::Int);
            return makeType(SK::Float);
        }
        case Builtin::Round:
            return makeType(SK::Int);
        case Builtin::Log:
        case Builtin::Exp:
        case Builtin::Sin:
        case Builtin::Cos:
        case Builtin::Tan:
            return makeType(SK::Float);
        case Builtin::Join:
            return makeType(SK::Text);
        case Builtin::HexEncode:
        case Builtin::Base64Encode:
        case Builtin::PathJoin:
            return makeType(SK::Text);
        case Builtin::ToJson:
        case Builtin::HexDecode:
        case Builtin::Base64Decode:
        case Builtin::CurrentDir:
        case Builtin::RunCommand:
            return resultOf(makeType(SK::Text), makeType(SK::Text));
        case Builtin::ParseJson:
            return resultOf(makeType(SK::Unknown), makeType(SK::Text));
        case Builtin::ListDir:
            return resultOf(listOf(makeType(SK::Text)), makeType(SK::Text));
        case Builtin::FileExists:
            return makeType(SK::Bool);
        case Builtin::RemoveFile:
        case Builtin::MakeDir:
            return resultOf(makeType(SK::Unit), makeType(SK::Text));
        case Builtin::TimestampSec:
            return makeType(SK::Int);
        case Builtin::SleepMs:
            return makeType(SK::Unit);
        default:
            return makeType(SK::Unit);
    }
}

SType Sema::checkCall(CallExpr* call) {
    checkReadWriteConflict(call->args, call->loc);
    std::vector<SType> argTypes;
    for (auto& a : call->args) argTypes.push_back(checkExpr(a.get()));

    if (call->callee && call->callee->kind == Expr::Kind::Ident) {
        auto* id = static_cast<IdentExpr*>(call->callee.get());
        const std::string& name = id->name;
        // 内置枚举构造器
        if (name == "成功" || name == "失败") {
            if (call->args.size() != 1) {
                diag_.error("李E3018", call->loc, "'" + name + "' 需要 1 个参数，但提供了 " +
                                                 std::to_string(call->args.size()) + " 个");
            }
            if (name == "失败") {
                SType ok = makeType(SK::Unknown);
                // 尝试从当前函数返回类型推断成功类型
                if (!fnStack_.empty() && fnStack_.back().returnType.kind == SK::Result &&
                    fnStack_.back().returnType.args.size() >= 1) {
                    ok = fnStack_.back().returnType.args[0];
                }
                return resultOf(ok, argTypes.empty() ? makeType(SK::Unknown) : argTypes[0]);
            }
            SType err = makeType(SK::Unknown);
            if (!fnStack_.empty() && fnStack_.back().returnType.kind == SK::Result &&
                fnStack_.back().returnType.args.size() >= 2) {
                err = fnStack_.back().returnType.args[1];
            }
            return resultOf(argTypes.empty() ? makeType(SK::Unknown) : argTypes[0], err);
        }
        if (name == "有") {
            if (call->args.size() != 1) {
                diag_.error("李E3018", call->loc, "'有' 需要 1 个参数，但提供了 " +
                                                 std::to_string(call->args.size()) + " 个");
            }
            return optionOf(argTypes.empty() ? makeType(SK::Unknown) : argTypes[0]);
        }
        Builtin b;
        if (lookupBuiltin(name, b)) {
            return builtinReturn(name, argTypes, call->args, call->loc);
        }
        auto fs = fnSigs.find(name);
        if (fs != fnSigs.end()) {
            const SType& ft = fs->second;
            if (call->args.size() != ft.args.size()) {
                diag_.error("李E3018", call->loc,
                            "函数 '" + name + "' 需要 " + std::to_string(ft.args.size()) +
                            " 个参数，但提供了 " + std::to_string(call->args.size()) + " 个");
            }
            for (size_t i = 0; i < call->args.size() && i < ft.args.size(); ++i) {
                expectAssignable(ft.args[i], argTypes[i], call->args[i]->loc,
                                 "调用 '" + name + "' 的第 " + std::to_string(i + 1) + " 个参数");
            }
            return ft.ret ? *ft.ret : makeType(SK::Unit);
        }
        if (VarInfo* v = lookupVar(name)) {
            v->used = true;
            if (v->type.kind == SK::Fn) {
                if (v->type.ret) return *v->type.ret;
                return makeType(SK::Unknown);
            }
            // 未知类型通常来自动态容器元素或前序错误，允许继续检查以减少级联诊断
            if (v->type.kind == SK::Unknown) return makeType(SK::Unknown);
            diag_.error("李E3017", call->loc, "'" + name + "' 不是可调用的函数");
            return makeType(SK::Unknown);
        }
        // 未定义标识符，复用表达式检查输出带建议的错误
        auto names = visibleNames();
        auto sug = suggestNames(name, names);
        diag_.error("李E3001", id->loc, "未定义的函数 '" + name + "'",
                    sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
        return makeType(SK::Unknown);
    }
    SType ct = checkExpr(call->callee.get());
    if (ct.kind == SK::Fn && ct.ret) return *ct.ret;
    if (ct.kind != SK::Unknown)
        diag_.error("李E3017", call->loc, "类型 " + typeToString(ct) + " 不能被调用");
    return makeType(SK::Unknown);
}

SType Sema::builtinMethodReturn(const SType& recv, const std::string& method,
                                const std::vector<SType>& args, SourceLoc loc,
                                bool& handled) {
    handled = true;
    auto arity = [&](int minA, int maxA) -> bool {
        if ((int)args.size() < minA || (int)args.size() > maxA) {
            std::string need = minA == maxA ? std::to_string(minA) : std::to_string(minA) + "~" + std::to_string(maxA);
            diag_.error("李E3018", loc,
                        "方法 '" + method + "' 需要 " + need + " 个参数，但提供了 " +
                        std::to_string(args.size()) + " 个");
            return false;
        }
        return true;
    };
    switch (recv.kind) {
        case SK::Unknown:
            return makeType(SK::Unknown);
        case SK::Text: {
            if (method == "长度" || method == "字节长度" || method == "字符数") { arity(0, 0); return makeType(SK::Int); }
            if (method == "切片") { arity(1, 2); return makeType(SK::Text); }
            if (method == "包含" || method == "开头是" || method == "结尾是") { arity(1, 1); return makeType(SK::Bool); }
            if (method == "查找") { arity(1, 1); return optionOf(makeType(SK::Int)); }
            if (method == "去前缀" || method == "去后缀") { arity(1, 1); return makeType(SK::Text); }
            if (method == "分割") { arity(1, 1); return listOf(makeType(SK::Text)); }
            if (method == "替换") { arity(2, 2); return makeType(SK::Text); }
            if (method == "转大写" || method == "转小写" || method == "去空白") { arity(0, 0); return makeType(SK::Text); }
            if (method == "重复") { arity(1, 1); return makeType(SK::Text); }
            if (method == "解析整数") { arity(0, 0); return resultOf(makeType(SK::Int), makeType(SK::Text)); }
            if (method == "解析浮点") { arity(0, 0); return resultOf(makeType(SK::Float), makeType(SK::Text)); }
            if (method == "字符列表") { arity(0, 0); return listOf(makeType(SK::Text)); }
            if (method == "转文本") { arity(0, 0); return makeType(SK::Text); }
            handled = false;
            return makeType(SK::Unknown);
        }
        case SK::Int:
        case SK::Float:
        case SK::Bool:
        case SK::Char: {
            if (method == "转文本") { arity(0, 0); return makeType(SK::Text); }
            handled = false;
            return makeType(SK::Unknown);
        }
        case SK::List: {
            SType elem = recv.args.empty() ? makeType(SK::Unknown) : recv.args[0];
            if (method == "推入") { arity(1, 1); return makeType(SK::Unit); }
            if (method == "清空") { arity(0, 0); return makeType(SK::Unit); }
            if (method == "弹出") { arity(0, 0); return optionOf(elem); }
            if (method == "长度") { arity(0, 0); return makeType(SK::Int); }
            if (method == "包含") { arity(1, 1); return makeType(SK::Bool); }
            if (method == "获取") { arity(1, 1); return optionOf(elem); }
            if (method == "设置") { arity(2, 2); return makeType(SK::Unit); }
            if (method == "切片") { arity(1, 2); return recv; }
            if (method == "反转") { arity(0, 0); return recv; }
            if (method == "转列表") { arity(0, 0); return recv; }
            if (method == "排序") { arity(0, 0); return recv; }
            if (method == "查找") { arity(1, 1); return optionOf(makeType(SK::Int)); }
            if (method == "合并") { arity(1, 1); return recv; }
            handled = false;
            return makeType(SK::Unknown);
        }
        case SK::Map: {
            SType kt = recv.args.size() > 0 ? recv.args[0] : makeType(SK::Unknown);
            SType vt = recv.args.size() > 1 ? recv.args[1] : makeType(SK::Unknown);
            if (method == "插入" || method == "设置") { arity(2, 2); return makeType(SK::Unit); }
            if (method == "获取") { arity(1, 1); return optionOf(vt); }
            if (method == "获取或") { arity(2, 2); return vt; }
            if (method == "包含") { arity(1, 1); return makeType(SK::Bool); }
            if (method == "删除") { arity(1, 1); return optionOf(vt); }
            if (method == "清空") { arity(0, 0); return makeType(SK::Unit); }
            if (method == "长度") { arity(0, 0); return makeType(SK::Int); }
            if (method == "键列表") { arity(0, 0); return listOf(kt); }
            if (method == "值列表") { arity(0, 0); return listOf(vt); }
            handled = false;
            return makeType(SK::Unknown);
        }
        case SK::Option: {
            SType inner = recv.args.empty() ? makeType(SK::Unknown) : recv.args[0];
            if (method == "是成功" || method == "是失败") { arity(0, 0); return makeType(SK::Bool); }
            if (method == "解包") { arity(0, 0); return inner; }
            if (method == "解包或") { arity(1, 1); return inner; }
            if (method == "映射") { arity(1, 1); return optionOf(makeType(SK::Unknown)); }
            if (method == "取值") { arity(0, 0); return inner; }
            handled = false;
            return makeType(SK::Unknown);
        }
        case SK::Result: {
            SType ok = recv.args.size() > 0 ? recv.args[0] : makeType(SK::Unknown);
            SType er = recv.args.size() > 1 ? recv.args[1] : makeType(SK::Unknown);
            if (method == "是成功" || method == "是失败") { arity(0, 0); return makeType(SK::Bool); }
            if (method == "解包") { arity(0, 0); return ok; }
            if (method == "解包或") { arity(1, 1); return ok; }
            if (method == "映射") { arity(1, 1); return resultOf(makeType(SK::Unknown), er); }
            if (method == "映射错误") { arity(1, 1); return resultOf(ok, makeType(SK::Unknown)); }
            if (method == "带上下文") { arity(1, 1); return resultOf(ok, makeType(SK::Text)); }
            handled = false;
            return makeType(SK::Unknown);
        }
        case SK::Box: {
            SType inner = recv.args.empty() ? makeType(SK::Unknown) : recv.args[0];
            if (method == "获取" || method == "取值") { arity(0, 0); return inner; }
            if (method == "设置") { arity(1, 1); return makeType(SK::Unit); }
            handled = false;
            return makeType(SK::Unknown);
        }
        default:
            handled = false;
            return makeType(SK::Unknown);
    }
}

SType Sema::checkMethodCall(MethodCallExpr* mc) {
    checkReadWriteConflict(mc->args, mc->loc);
    std::vector<SType> argTypes;
    // 静态构造调用：类型名.方法(...)
    // 局部变量可以遮蔽内置类型名与枚举名，此时按普通接收者解析
    if (mc->receiver && mc->receiver->kind == Expr::Kind::Ident &&
        !lookupVar(static_cast<IdentExpr*>(mc->receiver.get())->name)) {
        auto* id = static_cast<IdentExpr*>(mc->receiver.get());
        const std::string& tn = id->name;
        bool handledStatic = false;
        if (tn == "列表" || tn == "List") {
            handledStatic = true;
            for (auto& a : mc->args) argTypes.push_back(checkExpr(a.get()));
            if (mc->method == "新建" || mc->method == "空") {
                if (!argTypes.empty())
                    diag_.error("李E3018", mc->loc, "'列表.新建()' 不需要参数");
                return listOf(makeType(SK::Unknown));
            }
            diag_.error("李E3017", mc->methodLoc, "类型 '列表' 没有静态方法 '" + mc->method + "'",
                        "可用：新建");
            return makeType(SK::Unknown);
        }
        if (tn == "映射" || tn == "Map") {
            handledStatic = true;
            for (auto& a : mc->args) argTypes.push_back(checkExpr(a.get()));
            if (mc->method == "新建" || mc->method == "空") {
                if (!argTypes.empty())
                    diag_.error("李E3018", mc->loc, "'映射.新建()' 不需要参数");
                SType mt = makeType(SK::Map);
                mt.args = {makeType(SK::Unknown), makeType(SK::Unknown)};
                return mt;
            }
            diag_.error("李E3017", mc->methodLoc, "类型 '映射' 没有静态方法 '" + mc->method + "'",
                        "可用：新建");
            return makeType(SK::Unknown);
        }
        if (tn == "盒" || tn == "Box") {
            handledStatic = true;
            for (auto& a : mc->args) argTypes.push_back(checkExpr(a.get()));
            if (mc->method == "新建") {
                if (argTypes.size() != 1)
                    diag_.error("李E3018", mc->loc, "'盒.新建()' 需要 1 个参数");
                SType bt = makeType(SK::Box);
                bt.args.push_back(argTypes.empty() ? makeType(SK::Unknown) : argTypes[0]);
                return bt;
            }
            diag_.error("李E3017", mc->methodLoc, "类型 '盒' 没有静态方法 '" + mc->method + "'",
                        "可用：新建");
            return makeType(SK::Unknown);
        }
        if (tn == "互斥" || tn == "原子" || tn == "单元") {
            handledStatic = true;
            for (auto& a : mc->args) argTypes.push_back(checkExpr(a.get()));
            if (mc->method == "新建") {
                if (argTypes.size() != 1)
                    diag_.error("李E3018", mc->loc, "'" + tn + ".新建()' 需要 1 个参数");
                SType bt = makeType(SK::Box);
                bt.args.push_back(argTypes.empty() ? makeType(SK::Unknown) : argTypes[0]);
                return bt;
            }
            diag_.error("李E3017", mc->methodLoc, "'" + tn + "' 没有静态方法 '" + mc->method + "'",
                        "可用：新建");
            return makeType(SK::Unknown);
        }
        if (tn == "文本" || tn == "String") {
            handledStatic = true;
            for (auto& a : mc->args) argTypes.push_back(checkExpr(a.get()));
            if (mc->method == "新建" || mc->method == "空") return makeType(SK::Text);
            if (mc->method == "从") {
                if (argTypes.size() != 1)
                    diag_.error("李E3018", mc->loc, "'文本.从()' 需要 1 个参数");
                return makeType(SK::Text);
            }
            diag_.error("李E3017", mc->methodLoc, "类型 '文本' 没有静态方法 '" + mc->method + "'");
            return makeType(SK::Unknown);
        }
        auto td = typeDecls.find(tn);
        if (td != typeDecls.end() && td->second.kind == SK::Enum) {
            handledStatic = true;
            for (auto& a : mc->args) argTypes.push_back(checkExpr(a.get()));
            auto& variants = enumVariants_[tn];
            auto vit = variants.find(mc->method);
            if (vit == variants.end()) {
                std::vector<std::string> names;
                for (const auto& kv : variants) names.push_back(kv.first);
                auto sug = suggestNames(mc->method, names);
                diag_.error("李E3016", mc->methodLoc,
                            "枚举 '" + tn + "' 没有变体 '" + mc->method + "'",
                            sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
                return td->second;
            }
            const auto& ft = vit->second;
            if (argTypes.size() != ft.size()) {
                diag_.error("李E3018", mc->loc,
                            "枚举变体 '" + tn + "." + mc->method + "' 需要 " + std::to_string(ft.size()) +
                            " 个参数，但提供了 " + std::to_string(argTypes.size()) + " 个");
            }
            for (size_t i = 0; i < argTypes.size() && i < ft.size(); ++i) {
                expectAssignable(ft[i], argTypes[i], mc->args[i]->loc, "变体参数");
            }
            return td->second;
        }
        (void)handledStatic;
    }

    SType recvT = checkExpr(mc->receiver.get());
    for (auto& a : mc->args) argTypes.push_back(checkExpr(a.get()));
    bool handled = false;
    SType ret = builtinMethodReturn(recvT, mc->method, argTypes, mc->loc, handled);
    if (handled) return ret;
    // 盒<结构> 自动解引用到内部类型查找用户方法
    SType lookupT = recvT;
    if (lookupT.kind == SK::Box && !lookupT.args.empty()) lookupT = lookupT.args[0];
    if (lookupT.kind == SK::Struct || lookupT.kind == SK::Enum) {
        auto mit = methods_.find(lookupT.name);
        if (mit != methods_.end()) {
            auto me = mit->second.find(mc->method);
            if (me != mit->second.end()) {
                const MethodSig& sig = me->second;
                size_t expected = sig.params.size() > 0 ? sig.params.size() - 1 : 0;
                if (argTypes.size() != expected) {
                    diag_.error("李E3018", mc->loc,
                                "方法 '" + lookupT.name + "." + mc->method + "' 需要 " +
                                std::to_string(expected) + " 个参数，但提供了 " +
                                std::to_string(argTypes.size()) + " 个");
                }
                for (size_t i = 0; i < argTypes.size() && i + 1 < sig.params.size(); ++i) {
                    expectAssignable(sig.params[i + 1], argTypes[i], mc->args[i]->loc,
                                     "方法 '" + mc->method + "' 的第 " + std::to_string(i + 1) + " 个参数");
                }
                return sig.ret;
            }
            std::vector<std::string> names = methodNamesFor(lookupT);
            auto sug = suggestNames(mc->method, names);
            diag_.error("李E3017", mc->methodLoc,
                        "类型 '" + lookupT.name + "' 没有方法 '" + mc->method + "'",
                        sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
            return makeType(SK::Unknown);
        }
    }
    if (lookupT.kind == SK::Dynamic) {
        auto tit = traitMethods_.find(lookupT.name);
        if (tit == traitMethods_.end()) {
            std::vector<std::string> cands;
            for (const auto& kv : traitDecls_) cands.push_back(kv.first);
            auto sug = suggestNames(lookupT.name, cands);
            diag_.error("李E3011", mc->methodLoc,
                        "动态分发引用了未知特征 '" + lookupT.name + "'",
                        sug.empty() ? "请确认特征已声明" : "你是否想写 '" + sug[0] + "'？");
            return makeType(SK::Unknown);
        }
        auto mit = tit->second.find(mc->method);
        if (mit != tit->second.end()) {
            const MethodSig& sig = mit->second;
            size_t expected = sig.params.size() > 0 ? sig.params.size() - 1 : 0;
            if (argTypes.size() != expected) {
                diag_.error("李E3018", mc->loc,
                            "特征方法 '" + lookupT.name + "." + mc->method + "' 需要 " +
                            std::to_string(expected) + " 个参数，但提供了 " +
                            std::to_string(argTypes.size()) + " 个");
            }
            for (size_t i = 0; i < argTypes.size() && i + 1 < sig.params.size(); ++i) {
                expectAssignable(sig.params[i + 1], argTypes[i], mc->args[i]->loc,
                                 "特征方法 '" + mc->method + "' 的第 " + std::to_string(i + 1) + " 个参数");
            }
            return sig.ret;
        }
        std::vector<std::string> names = methodNamesFor(lookupT);
        auto sug = suggestNames(mc->method, names);
        diag_.error("李E3017", mc->methodLoc,
                    "特征 '" + lookupT.name + "' 没有方法 '" + mc->method + "'",
                    sug.empty() ? "" : "你是否想写 '" + sug[0] + "'？");
        return makeType(SK::Unknown);
    }
    if (recvT.kind == SK::Unknown) return makeType(SK::Unknown);
    {
        std::vector<std::string> names = methodNamesFor(recvT);
        auto sug = suggestNames(mc->method, names);
        std::string hint = sug.empty() ? "请检查方法名拼写或接收者类型"
                                       : "你是否想写 '" + sug[0] + "'？";
        diag_.error("李E3017", mc->methodLoc,
                    "类型 " + typeToString(recvT) + " 没有方法 '" + mc->method + "'", hint);
    }
    return makeType(SK::Unknown);
}

void Sema::checkFn(FnDecl& fn, const std::string& selfTypeName) {
    if (!fn.body) return;
    FnContext ctx;
    ctx.name = fn.name;
    pushGenerics(fn.generics);
    ctx.returnType = fn.retType ? resolveType(fn.retType.get(), false, selfTypeName)
                                : makeType(SK::Unit);
    pushScope(fn.loc);
    for (const auto& p : fn.params) {
        VarInfo info;
        if (p.name == "自身" && !selfTypeName.empty()) {
            info.type = makeNamed(SK::Struct, selfTypeName);
            auto it = typeDecls.find(selfTypeName);
            if (it != typeDecls.end()) info.type = it->second;
            // 实现块中的方法接收者允许修改自身字段（字段级可变性由类型声明控制，当前核心按可变接收者处理）
            info.mutable_ = true;
        } else {
            info.type = resolveTypeOrUnknown(p.type, selfTypeName);
        }
        info.loc = p.loc;
        info.used = (p.name == "自身");
        if (!p.name.empty()) declareVar(p.name, info, p.loc);
    }
    fnStack_.push_back(ctx);
    SType bodyT = checkBlock(fn.body.get(), false);
    FnContext& cur = fnStack_.back();
    if (fn.body->tail) {
        if (cur.returnType.kind != SK::Unit)
            expectAssignable(cur.returnType, bodyT, fn.body->tail->loc, "函数 '" + fn.name + "' 的返回值");
        else if (bodyT.kind != SK::Unit && bodyT.kind != SK::Unknown)
            diag_.error("李E3006", fn.body->tail->loc,
                        "返回类型为 无 的函数不应返回 " + typeToString(bodyT) + " 类型的值");
    } else if (cur.returnType.kind != SK::Unit && cur.returnType.kind != SK::Unknown &&
               !cur.sawReturn) {
        diag_.error("李E3006", fn.loc,
                    "函数 '" + fn.name + "' 应返回 " + typeToString(cur.returnType) + "，但函数体没有返回值");
    }
    fnStack_.pop_back();
    popScope();
    popGenerics();
}

void Sema::analyze() {
    collectDecls();
    for (auto& d : mod_.decls) {
        if (d.kind == DeclKind::Fn && d.fn) {
            checkFn(*d.fn, "");
        }
    }
    for (auto& md : methodDecls_) {
        if (!md.fn) continue;
        pushGenerics(md.generics);
        checkFn(*md.fn, md.selfType);
        popGenerics();
    }
    if (!mod_.topStmts.empty()) {
        FnContext ctx;
        ctx.name = "<入口>";
        ctx.returnType = makeType(SK::Unit);
        fnStack_.push_back(ctx);
        pushScope(SourceLoc{});
        for (auto& st : mod_.topStmts) checkStmt(st.get());
        popScope();
        fnStack_.pop_back();
    }
}

} // namespace li
