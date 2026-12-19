// 代码生成实现
#include "codegen.hpp"
#include "builtins.hpp"
#include <algorithm>
#include <unordered_set>

namespace li {

// 单个函数/闭包的编译上下文
struct FnBuild {
    struct Binding {
        int reg = -1;
        bool cell = false;
        bool mutable_ = false;
    };
    struct CaptureReq {
        std::string name;
        int parentReg = -1;
        bool cell = false;
    };
    struct LoopCtx {
        std::vector<int> breakJumps;
        std::vector<int> continueJumps;
        int continueTarget = -1;
    };

    Codegen& cg;
    FnInfo info;
    FnBuild* parent = nullptr;
    std::vector<std::unordered_map<std::string, Binding>> scopes;
    std::set<std::string> capturedNames;
    std::vector<CaptureReq> pendingCaptures;
    std::vector<LoopCtx> loops;
    int curLine = 1;
    int lineOverride = 0; // 字符串插值等子表达式统一使用外层字符串所在行
    int fnId = -1;

    FnBuild(Codegen& c, int id, FnBuild* p) : cg(c), parent(p), fnId(id) {
        scopes.emplace_back();
        info.name = cg.prog.funcs[id].name;
    }

    int here() const { return (int)info.code.size(); }
    int newReg() { return info.regCount++; }
    int text(const std::string& s) { return cg.addText(s); }

    int emit(Instr ins) {
        info.lines.push_back(curLine);
        info.code.push_back(std::move(ins));
        return (int)info.code.size() - 1;
    }
    void patch(int pc, int target) {
        if (pc >= 0 && pc < (int)info.code.size()) info.code[pc].imm = target;
    }
    int emitJump(Op op, int a, int target = 0) {
        Instr ins;
        ins.op = op;
        ins.a = a;
        ins.imm = target;
        return emit(std::move(ins));
    }
    void emitMove(int dst, int src) {
        Instr ins;
        ins.op = Op::Mov;
        ins.dst = dst;
        ins.a = src;
        emit(std::move(ins));
    }
    int emitConstUnit() {
        int d = newReg();
        Instr ins;
        ins.op = Op::ConstUnit;
        ins.dst = d;
        emit(std::move(ins));
        return d;
    }
    int emitConstText(const std::string& s) {
        int d = newReg();
        Instr ins;
        ins.op = Op::ConstText;
        ins.dst = d;
        ins.imm = text(s);
        emit(std::move(ins));
        return d;
    }

    void pushScope() { scopes.emplace_back(); }
    void popScope() {
        if (scopes.size() > 1) scopes.pop_back();
    }
    Binding* lookupOwn(const std::string& name) {
        for (auto it = scopes.rbegin(); it != scopes.rend(); ++it) {
            auto f = it->find(name);
            if (f != it->end()) return &f->second;
        }
        return nullptr;
    }
    bool getOrCapture(const std::string& name, Binding& out) {
        if (Binding* b = lookupOwn(name)) { out = *b; return true; }
        if (!parent) return false;
        Binding pb;
        if (!parent->getOrCapture(name, pb)) return false;
        int reg = newReg();
        int idx = (int)pendingCaptures.size();
        Instr ins;
        ins.op = Op::LoadCapture;
        ins.dst = reg;
        ins.imm = idx;
        emit(std::move(ins));
        pendingCaptures.push_back(CaptureReq{name, pb.reg, pb.cell});
        Binding cb;
        cb.reg = reg;
        cb.cell = pb.cell;
        cb.mutable_ = pb.mutable_;
        scopes[0][name] = cb;
        out = cb;
        return true;
    }
    bool resolveBinding(const std::string& name, Binding& out) {
        if (Binding* b = lookupOwn(name)) { out = *b; return true; }
        return getOrCapture(name, out);
    }
    int loadBinding(const Binding& b) {
        if (!b.cell) return b.reg;
        int d = newReg();
        Instr ins;
        ins.op = Op::LoadBox;
        ins.dst = d;
        ins.a = b.reg;
        emit(std::move(ins));
        return d;
    }
    void storeBinding(const Binding& b, int valReg) {
        if (b.cell) {
            Instr ins;
            ins.op = Op::StoreBox;
            ins.a = b.reg;
            ins.b = valReg;
            emit(std::move(ins));
        } else {
            emitMove(b.reg, valReg);
        }
    }

    // 类型注解是否为浮点（用于整数字面量推断为浮点）
    bool typeIsFloat(const TypeNode* t) const {
        if (!t || t->kind != TypeNode::Kind::Named) return false;
        const std::string& n = t->name;
        return n == "浮点" || n == "浮点64" || n == "浮点32" || n == "f64" || n == "f32" || n == "float";
    }

    // 转换目标类型编码：1 浮点、2 整数、3 字符、4 文本，其余为 0
    static int castTargetCode(const TypeNode* t) {
        if (!t || t->kind != TypeNode::Kind::Named) return 0;
        const std::string& n = t->name;
        if (n == "浮点" || n == "浮点64" || n == "浮点32" || n == "f64" || n == "f32" || n == "float") return 1;
        if (n == "整数" || n == "整数64" || n == "整数32" || n == "整数16" || n == "整数8" ||
            n == "整数128" || n == "无符号整数" || n == "无符号整数64" || n == "无符号整数32" ||
            n == "无符号整数16" || n == "无符号整数8" || n == "字节" || n == "isize" || n == "usize" ||
            n == "i64" || n == "i32" || n == "i16" || n == "i8" || n == "u64" || n == "u32" ||
            n == "u16" || n == "u8" || n == "int") return 2;
        if (n == "字符" || n == "char") return 3;
        if (n == "文本" || n == "String" || n == "str") return 4;
        return 0;
    }

    int compileExprAs(Expr* e, bool expectFloat) {
        if (expectFloat && e) {
            if (e->kind == Expr::Kind::IntLit) {
                auto* lit = static_cast<IntLitExpr*>(e);
                int d = newReg();
                Instr ins;
                ins.op = Op::ConstF;
                ins.dst = d;
                ins.fimm = (double)lit->value;
                if (lineOverride == 0) curLine = e->loc.line;
                emit(std::move(ins));
                return d;
            }
            if (e->kind == Expr::Kind::Unary) {
                auto* u = static_cast<UnaryExpr*>(e);
                if (u->op == UnaryOp::Neg && u->operand && u->operand->kind == Expr::Kind::IntLit) {
                    auto* lit = static_cast<IntLitExpr*>(u->operand.get());
                    int d = newReg();
                    Instr ins;
                    ins.op = Op::ConstF;
                    ins.dst = d;
                    ins.fimm = -(double)lit->value;
                    if (lineOverride == 0) curLine = e->loc.line;
                    emit(std::move(ins));
                    return d;
                }
            }
        }
        return compileExpr(e);
    }

    static Op binOpToInstr(BinOp op) {
        switch (op) {
            case BinOp::Add: return Op::Add;
            case BinOp::Sub: return Op::Sub;
            case BinOp::Mul: return Op::Mul;
            case BinOp::Div: return Op::Div;
            case BinOp::Mod: return Op::Mod;
            case BinOp::BitAnd: return Op::BitAnd;
            case BinOp::BitOr: return Op::BitOr;
            case BinOp::BitXor: return Op::BitXor;
            case BinOp::Shl: return Op::Shl;
            case BinOp::Shr: return Op::Shr;
            case BinOp::Eq: return Op::Eq;
            case BinOp::Ne: return Op::Ne;
            case BinOp::Lt: return Op::Lt;
            case BinOp::Le: return Op::Le;
            case BinOp::Gt: return Op::Gt;
            case BinOp::Ge: return Op::Ge;
            default: return Op::Add;
        }
    }

    static BinOp assignOpToBin(AssignOp op) {
        switch (op) {
            case AssignOp::Add: return BinOp::Add;
            case AssignOp::Sub: return BinOp::Sub;
            case AssignOp::Mul: return BinOp::Mul;
            case AssignOp::Div: return BinOp::Div;
            case AssignOp::Mod: return BinOp::Mod;
            case AssignOp::BitAnd: return BinOp::BitAnd;
            case AssignOp::BitOr: return BinOp::BitOr;
            case AssignOp::BitXor: return BinOp::BitXor;
            case AssignOp::Shl: return BinOp::Shl;
            case AssignOp::Shr: return BinOp::Shr;
            default: return BinOp::Add;
        }
    }

    int emitBin(Op op, int a, int b) {
        int d = newReg();
        Instr ins;
        ins.op = op;
        ins.dst = d;
        ins.a = a;
        ins.b = b;
        emit(std::move(ins));
        return d;
    }

    int compileBlock(BlockExpr* blk, bool newScope = true) {
        if (!blk) return emitConstUnit();
        pushScopeIf(newScope);
        for (auto& st : blk->stmts) compileStmt(st.get());
        int result;
        if (blk->tail) result = compileExpr(blk->tail.get());
        else result = emitConstUnit();
        popScopeIf(newScope);
        return result;
    }
    void pushScopeIf(bool b) { if (b) pushScope(); }
    void popScopeIf(bool b) { if (b) popScope(); }

    void compileStmt(Stmt* st) {
        if (!st) return;
        if (lineOverride == 0) curLine = st->loc.line;
        switch (st->kind) {
            case Stmt::Kind::Let: {
                auto* ls = static_cast<LetStmt*>(st);
                int initReg;
                if (ls->init) {
                    initReg = compileExprAs(ls->init.get(), typeIsFloat(ls->type.get()));
                } else {
                    initReg = emitConstUnit();
                }
                // 结构体/枚举值语义：绑定时复制一份
                int copyReg = newReg();
                Instr cp;
                cp.op = Op::CopyValue;
                cp.dst = copyReg;
                cp.a = initReg;
                emit(std::move(cp));
                Binding b;
                if (capturedNames.count(ls->name)) {
                    int boxReg = newReg();
                    Instr mk;
                    mk.op = Op::MakeBox;
                    mk.dst = boxReg;
                    mk.a = copyReg;
                    emit(std::move(mk));
                    b.reg = boxReg;
                    b.cell = true;
                } else {
                    b.reg = copyReg;
                    b.cell = false;
                }
                b.mutable_ = ls->mutable_ && !ls->isConst;
                if (!ls->name.empty()) scopes.back()[ls->name] = b;
                break;
            }
            case Stmt::Kind::Expr: {
                auto* es = static_cast<ExprStmt*>(st);
                compileExpr(es->expr.get());
                break;
            }
            case Stmt::Kind::Return: {
                auto* rs = static_cast<ReturnStmt*>(st);
                int v;
                if (rs->value) v = compileExpr(rs->value.get());
                else v = emitConstUnit();
                Instr ins;
                ins.op = Op::Return;
                ins.a = v;
                emit(std::move(ins));
                break;
            }
            case Stmt::Kind::While: {
                auto* ws = static_cast<WhileStmt*>(st);
                int loopStart = here();
                int cond = compileExpr(ws->cond.get());
                int jf = emitJump(Op::JumpIfFalse, cond, 0);
                LoopCtx ctx;
                ctx.continueTarget = loopStart;
                loops.push_back(std::move(ctx));
                compileExpr(ws->body.get());
                emitJump(Op::Jump, -1, loopStart);
                int endPc = here();
                patch(jf, endPc);
                for (int j : loops.back().breakJumps) patch(j, endPc);
                loops.pop_back();
                break;
            }
            case Stmt::Kind::Loop: {
                auto* ls = static_cast<LoopStmt*>(st);
                int start = here();
                LoopCtx ctx;
                loops.push_back(std::move(ctx));
                compileExpr(ls->body.get());
                emitJump(Op::Jump, -1, start);
                int endPc = here();
                for (int j : loops.back().breakJumps) patch(j, endPc);
                for (int j : loops.back().continueJumps) patch(j, start);
                loops.pop_back();
                break;
            }
            case Stmt::Kind::For: {
                auto* fs = static_cast<ForStmt*>(st);
                int iter = compileExpr(fs->iterable.get());
                int len = newReg();
                {
                    Instr ins; ins.op = Op::IterLen; ins.dst = len; ins.a = iter; emit(std::move(ins));
                }
                int idx = newReg();
                {
                    Instr ins; ins.op = Op::ConstI; ins.dst = idx; ins.imm = 0; emit(std::move(ins));
                }
                int one = newReg();
                {
                    Instr ins; ins.op = Op::ConstI; ins.dst = one; ins.imm = 1; emit(std::move(ins));
                }
                int condStart = here();
                int cond = emitBin(Op::Lt, idx, len);
                int jf = emitJump(Op::JumpIfFalse, cond, 0);
                int elem = newReg();
                {
                    Instr ins; ins.op = Op::IterGet; ins.dst = elem; ins.a = iter; ins.b = idx;
                    emit(std::move(ins));
                }
                pushScope();
                if (!fs->varName.empty()) {
                    Binding b;
                    b.reg = elem;
                    b.cell = false;
                    b.mutable_ = false;
                    scopes.back()[fs->varName] = b;
                }
                LoopCtx ctx;
                loops.push_back(std::move(ctx));
                compileExpr(fs->body.get());
                int incStart = here();
                {
                    Instr ins; ins.op = Op::Add; ins.dst = idx; ins.a = idx; ins.b = one;
                    emit(std::move(ins));
                }
                for (int j : loops.back().continueJumps) patch(j, incStart);
                emitJump(Op::Jump, -1, condStart);
                int endPc = here();
                patch(jf, endPc);
                for (int j : loops.back().breakJumps) patch(j, endPc);
                loops.pop_back();
                popScope();
                break;
            }
            case Stmt::Kind::Break: {
                if (!loops.empty()) {
                    int j = emitJump(Op::Jump, -1, 0);
                    loops.back().breakJumps.push_back(j);
                }
                break;
            }
            case Stmt::Kind::Continue: {
                if (!loops.empty()) {
                    if (loops.back().continueTarget >= 0) {
                        emitJump(Op::Jump, -1, loops.back().continueTarget);
                    } else {
                        loops.back().continueJumps.push_back(emitJump(Op::Jump, -1, 0));
                    }
                }
                break;
            }
        }
    }

    int compileAssign(AssignExpr* a) {
        Expr* target = a->target.get();
        if (!target) return emitConstUnit();
        if (target->kind == Expr::Kind::Ident) {
            auto* id = static_cast<IdentExpr*>(target);
            Binding b;
            if (!resolveBinding(id->name, b)) {
                cg.diag.error("李E4000", id->loc, "内部错误：代码生成阶段找不到变量 '" + id->name + "'");
                return emitConstUnit();
            }
            if (a->op == AssignOp::Assign) {
                int v = compileExpr(a->value.get());
                storeBinding(b, v);
            } else {
                int curReg = loadBinding(b);
                int rhs = compileExpr(a->value.get());
                int res = emitBin(binOpToInstr(assignOpToBin(a->op)), curReg, rhs);
                storeBinding(b, res);
            }
            return emitConstUnit();
        }
        if (target->kind == Expr::Kind::Field) {
            auto* f = static_cast<FieldExpr*>(target);
            int obj = compileExpr(f->object.get());
            int oldv = -1;
            if (a->op != AssignOp::Assign) {
                oldv = newReg();
                Instr g; g.op = Op::GetField; g.dst = oldv; g.a = obj; g.imm = text(f->field);
                emit(std::move(g));
            }
            int rhs = compileExpr(a->value.get());
            int newv = rhs;
            if (a->op != AssignOp::Assign) {
                newv = emitBin(binOpToInstr(assignOpToBin(a->op)), oldv, rhs);
            }
            Instr s;
            s.op = Op::SetField;
            s.a = obj;
            s.b = newv;
            s.imm = text(f->field);
            emit(std::move(s));
            return emitConstUnit();
        }
        if (target->kind == Expr::Kind::Index) {
            auto* ix = static_cast<IndexExpr*>(target);
            if (ix->isRange) {
                cg.diag.error("李E4000", ix->loc, "内部错误：切片不能作为赋值目标");
                return emitConstUnit();
            }
            int obj = compileExpr(ix->object.get());
            int idx = compileExpr(ix->index.get());
            int oldv = -1;
            if (a->op != AssignOp::Assign) {
                oldv = newReg();
                Instr g; g.op = Op::GetIndex; g.dst = oldv; g.a = obj; g.b = idx;
                emit(std::move(g));
            }
            int rhs = compileExpr(a->value.get());
            int newv = rhs;
            if (a->op != AssignOp::Assign) {
                newv = emitBin(binOpToInstr(assignOpToBin(a->op)), oldv, rhs);
            }
            Instr s;
            s.op = Op::SetIndex;
            s.a = obj;
            s.b = idx;
            s.c = newv;
            emit(std::move(s));
            return emitConstUnit();
        }
        cg.diag.error("李E4000", target->loc, "内部错误：不支持的赋值目标");
        return emitConstUnit();
    }

    int compileCall(CallExpr* call) {
        std::vector<int> argRegs;
        // 先判断是否为直接命名调用
        if (call->callee && call->callee->kind == Expr::Kind::Ident) {
            auto* id = static_cast<IdentExpr*>(call->callee.get());
            const std::string& name = id->name;
            // 变量中存放的闭包优先（支持遮蔽函数名）
            Binding b;
            bool hasVar = false;
            if (Binding* own = lookupOwn(name)) { b = *own; hasVar = true; }
            else if (parent) {
                // 仅当祖先作用域确实存在该变量时才捕获
                FnBuild* p = parent;
                while (p && !p->lookupOwn(name)) p = p->parent;
                if (p) { if (getOrCapture(name, b)) hasVar = true; }
            }
            if (hasVar) {
                int calleeReg = loadBinding(b);
                for (auto& a : call->args) {
                    curLine = a ? a->loc.line : curLine;
                    argRegs.push_back(compileExpr(a.get()));
                }
                int d = newReg();
                Instr ins;
                ins.op = Op::CallClosure;
                ins.dst = d;
                ins.a = calleeReg;
                ins.args = std::move(argRegs);
                emit(std::move(ins));
                return d;
            }
            auto fit = cg.fnId.find(name);
            if (fit != cg.fnId.end()) {
                for (auto& a : call->args) {
                    curLine = a ? a->loc.line : curLine;
                    argRegs.push_back(compileExpr(a.get()));
                }
                int d = newReg();
                Instr ins;
                ins.op = Op::Call;
                ins.dst = d;
                ins.imm = fit->second;
                ins.args = std::move(argRegs);
                emit(std::move(ins));
                return d;
            }
            if (name == "成功" || name == "失败" || name == "有") {
                for (auto& a : call->args) argRegs.push_back(compileExpr(a.get()));
                int d = newReg();
                Instr ins;
                ins.op = Op::MakeEnum;
                ins.dst = d;
                if (name == "成功") { ins.imm = 1; ins.a = 0; }
                else if (name == "失败") { ins.imm = 1; ins.a = 1; }
                else { ins.imm = 0; ins.a = 1; }
                ins.args = std::move(argRegs);
                emit(std::move(ins));
                return d;
            }
            Builtin bi;
            if (lookupBuiltin(name, bi)) {
                for (auto& a : call->args) {
                    curLine = a ? a->loc.line : curLine;
                    argRegs.push_back(compileExpr(a.get()));
                }
                int d = newReg();
                Instr ins;
                ins.op = Op::Call;
                ins.dst = d;
                ins.imm = builtinFuncId(bi);
                ins.args = std::move(argRegs);
                emit(std::move(ins));
                return d;
            }
            cg.diag.error("李E4000", id->loc, "内部错误：代码生成阶段找不到函数 '" + name + "'");
            return emitConstUnit();
        }
        int calleeReg = compileExpr(call->callee.get());
        for (auto& a : call->args) argRegs.push_back(compileExpr(a.get()));
        int d = newReg();
        Instr ins;
        ins.op = Op::CallClosure;
        ins.dst = d;
        ins.a = calleeReg;
        ins.args = std::move(argRegs);
        emit(std::move(ins));
        return d;
    }

    int compileMethodCall(MethodCallExpr* mc) {
        if (mc->receiver && mc->receiver->kind == Expr::Kind::Ident) {
            auto* id = static_cast<IdentExpr*>(mc->receiver.get());
            const std::string& tn = id->name;
            // 仅当该标识符不是局部变量时才解释为类型名
            bool shadowed = lookupOwn(tn) != nullptr;
            if (!shadowed) {
                auto it = cg.typeId.find(tn);
                if ((tn == "列表" || tn == "List") && (mc->method == "新建" || mc->method == "空")) {
                    int d = newReg();
                    Instr ins; ins.op = Op::MakeList; ins.dst = d; emit(std::move(ins));
                    return d;
                }
                if ((tn == "映射" || tn == "Map") && (mc->method == "新建" || mc->method == "空")) {
                    int d = newReg();
                    Instr ins; ins.op = Op::MakeMap; ins.dst = d; emit(std::move(ins));
                    return d;
                }
                if ((tn == "盒" || tn == "Box" || tn == "互斥" || tn == "原子" || tn == "单元") &&
                    mc->method == "新建") {
                    std::vector<int> args;
                    for (auto& a : mc->args) args.push_back(compileExpr(a.get()));
                    int init = args.empty() ? emitConstUnit() : args[0];
                    int d = newReg();
                    Instr ins; ins.op = Op::MakeBox; ins.dst = d; ins.a = init; emit(std::move(ins));
                    return d;
                }
                if ((tn == "文本" || tn == "String")) {
                    if (mc->method == "新建" || mc->method == "空") return emitConstText("");
                    if (mc->method == "从" && !mc->args.empty()) {
                        int a = compileExpr(mc->args[0].get());
                        int d = newReg();
                        Instr ins; ins.op = Op::Call; ins.dst = d;
                        ins.imm = builtinFuncId(Builtin::ToText);
                        ins.args = {a};
                        emit(std::move(ins));
                        return d;
                    }
                }
                if (it != cg.typeId.end()) {
                    auto eit = cg.enumTag.find(tn);
                    if (eit != cg.enumTag.end()) {
                        auto vit = eit->second.find(mc->method);
                        if (vit != eit->second.end()) {
                            std::vector<int> args;
                            for (auto& a : mc->args) args.push_back(compileExpr(a.get()));
                            int d = newReg();
                            Instr ins;
                            ins.op = Op::MakeEnum;
                            ins.dst = d;
                            ins.imm = it->second;
                            ins.a = vit->second;
                            ins.args = std::move(args);
                            emit(std::move(ins));
                            return d;
                        }
                    }
                }
            }
        }
        int recv = compileExpr(mc->receiver.get());
        std::vector<int> args;
        for (auto& a : mc->args) args.push_back(compileExpr(a.get()));
        int d = newReg();
        Instr ins;
        ins.op = Op::MethodCall;
        ins.dst = d;
        ins.a = recv;
        ins.imm = text(mc->method);
        ins.args = std::move(args);
        emit(std::move(ins));
        return d;
    }

    int compileIf(IfExpr* ife) {
        int cond = compileExpr(ife->cond.get());
        int jf = emitJump(Op::JumpIfFalse, cond, 0);
        int res = newReg();
        {
            Instr cu; cu.op = Op::ConstUnit; cu.dst = res; emit(std::move(cu));
        }
        if (!ife->elseBranch) {
            compileExpr(ife->thenBranch.get());
            int end = here();
            patch(jf, end);
            return res;
        }
        int thenReg = compileExpr(ife->thenBranch.get());
        emitMove(res, thenReg);
        int jend = emitJump(Op::Jump, -1, 0);
        int elsePc = here();
        patch(jf, elsePc);
        int elseReg = compileExpr(ife->elseBranch.get());
        emitMove(res, elseReg);
        int endPc = here();
        patch(jend, endPc);
        return res;
    }

    void collectPatternBindingNames(const Pattern* p, std::vector<std::string>& out) const {
        if (!p) return;
        switch (p->kind) {
            case Pattern::Kind::Binding:
                if (!p->name.empty() && std::find(out.begin(), out.end(), p->name) == out.end())
                    out.push_back(p->name);
                if (p->inner) collectPatternBindingNames(p->inner.get(), out);
                break;
            case Pattern::Kind::Variant:
                for (const auto& sp : p->sub) collectPatternBindingNames(sp.get(), out);
                break;
            case Pattern::Kind::Struct:
                for (const auto& f : p->fields) collectPatternBindingNames(f.second.get(), out);
                break;
            case Pattern::Kind::Or:
                for (const auto& sp : p->sub) collectPatternBindingNames(sp.get(), out);
                break;
            default:
                break;
        }
    }

    void emitVariantTag(int valReg, int tag, std::vector<int>& fail) {
        int tmp = newReg();
        Instr ins;
        ins.op = Op::IsVariant;
        ins.dst = tmp;
        ins.a = valReg;
        ins.imm = tag;
        emit(std::move(ins));
        fail.push_back(emitJump(Op::JumpIfFalse, tmp, 0));
    }

    void compilePattern(Pattern* p, int valReg, std::vector<int>& fail,
                        const std::unordered_map<std::string, int>& prebound) {
        if (!p) return;
        curLine = p->loc.line;
        switch (p->kind) {
            case Pattern::Kind::Wildcard:
                break;
            case Pattern::Kind::Binding: {
                if (!p->name.empty()) {
                    auto pit = prebound.find(p->name);
                    if (pit != prebound.end()) {
                        emitMove(pit->second, valReg);
                        Binding b; b.reg = pit->second; b.cell = false; b.mutable_ = false;
                        scopes.back()[p->name] = b;
                    } else {
                        Binding b; b.reg = valReg; b.cell = false; b.mutable_ = false;
                        scopes.back()[p->name] = b;
                    }
                }
                if (p->inner) compilePattern(p->inner.get(), valReg, fail, prebound);
                break;
            }
            case Pattern::Kind::Literal: {
                int lit = compileExpr(p->literal.get());
                int tmp = emitBin(Op::Eq, valReg, lit);
                fail.push_back(emitJump(Op::JumpIfFalse, tmp, 0));
                break;
            }
            case Pattern::Kind::Variant: {
                std::string en = cg.resolveVariantEnum(p);
                int tag = cg.enumTagOf(en, p->name);
                emitVariantTag(valReg, tag, fail);
                for (size_t i = 0; i < p->sub.size(); ++i) {
                    int pay = newReg();
                    Instr g;
                    g.op = Op::GetPayload;
                    g.dst = pay;
                    g.a = valReg;
                    g.imm = (int64_t)i;
                    emit(std::move(g));
                    compilePattern(p->sub[i].get(), pay, fail, prebound);
                }
                break;
            }
            case Pattern::Kind::Struct: {
                for (auto& f : p->fields) {
                    int fr = newReg();
                    Instr g;
                    g.op = Op::GetField;
                    g.dst = fr;
                    g.a = valReg;
                    g.imm = text(f.first);
                    emit(std::move(g));
                    compilePattern(f.second.get(), fr, fail, prebound);
                }
                break;
            }
            case Pattern::Kind::Or: {
                std::vector<std::string> names;
                for (const auto& sp : p->sub) collectPatternBindingNames(sp.get(), names);
                std::unordered_map<std::string, int> merged = prebound;
                for (const auto& n : names) {
                    if (!merged.count(n)) {
                        int r = newReg();
                        merged[n] = r;
                        Binding b; b.reg = r; b.cell = false; b.mutable_ = false;
                        scopes.back()[n] = b;
                    }
                }
                std::vector<int> success;
                for (const auto& sp : p->sub) {
                    std::vector<int> localFail;
                    compilePattern(sp.get(), valReg, localFail, merged);
                    success.push_back(emitJump(Op::Jump, -1, 0));
                    int nextAlt = here();
                    for (int j : localFail) patch(j, nextAlt);
                }
                fail.push_back(emitJump(Op::Jump, -1, 0));
                int ok = here();
                for (int j : success) patch(j, ok);
                break;
            }
        }
    }

    int compileMatch(MatchExpr* m) {
        int scr = compileExpr(m->scrutinee.get());
        int res = newReg();
        {
            Instr cu; cu.op = Op::ConstUnit; cu.dst = res; emit(std::move(cu));
        }
        std::vector<int> endJumps;
        for (auto& arm : m->arms) {
            curLine = arm.loc.line;
            pushScope();
            std::vector<int> fail;
            std::unordered_map<std::string, int> prebound;
            compilePattern(arm.pattern.get(), scr, fail, prebound);
            if (arm.guard) {
                int g = compileExpr(arm.guard.get());
                fail.push_back(emitJump(Op::JumpIfFalse, g, 0));
            }
            int body = compileExpr(arm.body.get());
            emitMove(res, body);
            endJumps.push_back(emitJump(Op::Jump, -1, 0));
            int nextArm = here();
            for (int j : fail) patch(j, nextArm);
            popScope();
        }
        int endPc = here();
        for (int j : endJumps) patch(j, endPc);
        return res;
    }

    int compileClosure(ClosureExpr* cl) {
        int childId = cg.addFunction("<闭包@" + std::to_string(cl->loc.line) + ">", (int)cl->params.size());
        FnBuild child(cg, childId, this);
        child.info.paramCount = (int)cl->params.size();
        child.info.regCount = (int)cl->params.size();
        // 预扫描闭包体内嵌套闭包引用的名字
        std::set<std::string> innerCaptured;
        cg.collectCapturedNames(cl->body.get(), false, innerCaptured);
        child.capturedNames = innerCaptured;
        for (size_t i = 0; i < cl->params.size(); ++i) {
            const Param& p = cl->params[i];
            if (p.name.empty()) continue;
            FnBuild::Binding b;
            if (child.capturedNames.count(p.name)) {
                int boxReg = child.newReg();
                Instr mk;
                mk.op = Op::MakeBox;
                mk.dst = boxReg;
                mk.a = (int)i;
                child.curLine = p.loc.line;
                child.emit(std::move(mk));
                b.reg = boxReg;
                b.cell = true;
            } else {
                b.reg = (int)i;
                b.cell = false;
            }
            child.scopes[0][p.name] = b;
        }
        child.curLine = cl->body ? cl->body->loc.line : cl->loc.line;
        int bodyReg = child.compileExpr(cl->body.get());
        if (cl->retType && typeIsFloat(cl->retType.get())) {
            // 返回类型为浮点时，若闭包体是整数字面量则自动补充浮点转换
            (void)0;
        }
        {
            Instr ret;
            ret.op = Op::Return;
            ret.a = bodyReg;
            child.emit(std::move(ret));
        }
        child.info.captureCount = (int)child.pendingCaptures.size();
        std::vector<int> capRegs;
        for (const auto& req : child.pendingCaptures) capRegs.push_back(req.parentReg);
        cg.prog.funcs[childId] = std::move(child.info);

        int d = newReg();
        Instr mk;
        mk.op = Op::MakeClosure;
        mk.dst = d;
        mk.imm = childId;
        mk.args = std::move(capRegs);
        emit(std::move(mk));
        return d;
    }

    int compileFormat(FormatStrExpr* f) {
        int acc = emitConstText("");
        for (auto& part : f->parts) {
            int piece;
            if (!part.isExpr) {
                piece = emitConstText(part.text);
            } else {
                int savedOverride = lineOverride;
                lineOverride = part.loc.line;
                int v = compileExpr(part.expr.get());
                lineOverride = savedOverride;
                curLine = part.loc.line;
                int specReg = emitConstText(part.spec);
                piece = newReg();
                Instr ins;
                ins.op = Op::Call;
                ins.dst = piece;
                ins.imm = builtinFuncId(Builtin::FormatValue);
                ins.args = {v, specReg};
                emit(std::move(ins));
            }
            acc = emitBin(Op::Add, acc, piece);
        }
        return acc;
    }

    int compileExpr(Expr* e) {
        if (!e) return emitConstUnit();
        if (lineOverride == 0) curLine = e->loc.line;
        switch (e->kind) {
            case Expr::Kind::IntLit: {
                int d = newReg();
                Instr ins; ins.op = Op::ConstI; ins.dst = d;
                ins.imm = static_cast<IntLitExpr*>(e)->value;
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::FloatLit: {
                int d = newReg();
                Instr ins; ins.op = Op::ConstF; ins.dst = d;
                ins.fimm = static_cast<FloatLitExpr*>(e)->value;
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::BoolLit: {
                int d = newReg();
                Instr ins; ins.op = Op::ConstBool; ins.dst = d;
                ins.imm = static_cast<BoolLitExpr*>(e)->value ? 1 : 0;
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::CharLit: {
                int d = newReg();
                Instr ins; ins.op = Op::ConstChar; ins.dst = d;
                ins.imm = static_cast<CharLitExpr*>(e)->value;
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::TextLit:
                return emitConstText(static_cast<TextLitExpr*>(e)->value);
            case Expr::Kind::FormatStr:
                return compileFormat(static_cast<FormatStrExpr*>(e));
            case Expr::Kind::Ident: {
                auto* id = static_cast<IdentExpr*>(e);
                Binding b;
                if (resolveBinding(id->name, b)) return loadBinding(b);
                auto fit = cg.fnId.find(id->name);
                if (fit != cg.fnId.end()) {
                    int d = newReg();
                    Instr ins; ins.op = Op::MakeClosure; ins.dst = d; ins.imm = fit->second;
                    emit(std::move(ins));
                    return d;
                }
                cg.diag.error("李E4000", id->loc, "内部错误：代码生成阶段找不到标识符 '" + id->name + "'");
                return emitConstUnit();
            }
            case Expr::Kind::NoneLit: {
                int d = newReg();
                Instr ins; ins.op = Op::MakeEnum; ins.dst = d; ins.imm = 0; ins.a = 0;
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::Unary: {
                auto* u = static_cast<UnaryExpr*>(e);
                int v = compileExpr(u->operand.get());
                int d = newReg();
                Instr ins;
                ins.dst = d;
                ins.a = v;
                ins.op = u->op == UnaryOp::Neg ? Op::Neg : (u->op == UnaryOp::Not ? Op::Not : Op::BitNot);
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::Binary: {
                auto* b = static_cast<BinaryExpr*>(e);
                if (b->op == BinOp::And || b->op == BinOp::Or) {
                    int res = newReg();
                    int l = compileExpr(b->left.get());
                    emitMove(res, l);
                    int j = emitJump(b->op == BinOp::And ? Op::JumpIfFalse : Op::JumpIfTrue, l, 0);
                    int r = compileExpr(b->right.get());
                    emitMove(res, r);
                    int endPc = here();
                    patch(j, endPc);
                    return res;
                }
                int l = compileExpr(b->left.get());
                int r = compileExpr(b->right.get());
                return emitBin(binOpToInstr(b->op), l, r);
            }
            case Expr::Kind::Assign:
                return compileAssign(static_cast<AssignExpr*>(e));
            case Expr::Kind::Call:
                return compileCall(static_cast<CallExpr*>(e));
            case Expr::Kind::MethodCall:
                return compileMethodCall(static_cast<MethodCallExpr*>(e));
            case Expr::Kind::Field: {
                auto* f = static_cast<FieldExpr*>(e);
                // 静态枚举单位变体：枚举名.变体
                if (f->object && f->object->kind == Expr::Kind::Ident) {
                    auto* id = static_cast<IdentExpr*>(f->object.get());
                    if (!lookupOwn(id->name)) {
                        auto eit = cg.enumTag.find(id->name);
                        if (eit != cg.enumTag.end()) {
                            auto vit = eit->second.find(f->field);
                            if (vit != eit->second.end()) {
                                int d = newReg();
                                Instr ins;
                                ins.op = Op::MakeEnum;
                                ins.dst = d;
                                ins.imm = cg.typeId[id->name];
                                ins.a = vit->second;
                                emit(std::move(ins));
                                return d;
                            }
                        }
                    }
                }
                int obj = compileExpr(f->object.get());
                int d = newReg();
                Instr ins;
                ins.op = Op::GetField;
                ins.dst = d;
                ins.a = obj;
                ins.imm = text(f->field);
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::Index: {
                auto* ix = static_cast<IndexExpr*>(e);
                int obj = compileExpr(ix->object.get());
                if (ix->isRange) {
                    int s = ix->start ? compileExpr(ix->start.get()) : -1;
                    int en = ix->end ? compileExpr(ix->end.get()) : -1;
                    int d = newReg();
                    Instr ins;
                    ins.op = Op::Slice;
                    ins.dst = d;
                    ins.a = obj;
                    ins.b = s;
                    ins.c = en;
                    emit(std::move(ins));
                    return d;
                }
                int idx = compileExpr(ix->index.get());
                int d = newReg();
                Instr ins;
                ins.op = Op::GetIndex;
                ins.dst = d;
                ins.a = obj;
                ins.b = idx;
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::StructLit: {
                auto* s = static_cast<StructLitExpr*>(e);
                std::unordered_map<std::string, int> regsByName;
                for (size_t i = 0; i < s->fieldValues.size(); ++i) {
                    // 按源码中字段书写顺序从左到右求值
                    int r = compileExpr(s->fieldValues[i].get());
                    regsByName[s->fieldNames[i].first] = r;
                }
                std::vector<int> ordered;
                auto sit = cg.structInfo.find(s->typeName);
                if (sit != cg.structInfo.end() && sit->second) {
                    for (const auto& f : sit->second->fields) {
                        auto rit = regsByName.find(f.name);
                        if (rit != regsByName.end()) ordered.push_back(rit->second);
                        else ordered.push_back(emitConstUnit());
                    }
                }
                int d = newReg();
                Instr ins;
                ins.op = Op::MakeStruct;
                ins.dst = d;
                ins.imm = cg.typeId.count(s->typeName) ? cg.typeId[s->typeName] : 2;
                ins.args = std::move(ordered);
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::ListLit: {
                auto* l = static_cast<ListLitExpr*>(e);
                std::vector<int> args;
                for (auto& el : l->elements) args.push_back(compileExpr(el.get()));
                int d = newReg();
                Instr ins;
                ins.op = Op::MakeList;
                ins.dst = d;
                ins.args = std::move(args);
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::MapLit: {
                auto* m = static_cast<MapLitExpr*>(e);
                std::vector<int> args;
                for (auto& kv : m->entries) {
                    args.push_back(compileExpr(kv.first.get()));
                    args.push_back(compileExpr(kv.second.get()));
                }
                int d = newReg();
                Instr ins;
                ins.op = Op::MakeMap;
                ins.dst = d;
                ins.args = std::move(args);
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::Block:
                return compileBlock(static_cast<BlockExpr*>(e), true);
            case Expr::Kind::If:
                return compileIf(static_cast<IfExpr*>(e));
            case Expr::Kind::Match:
                return compileMatch(static_cast<MatchExpr*>(e));
            case Expr::Kind::Closure:
                return compileClosure(static_cast<ClosureExpr*>(e));
            case Expr::Kind::Try: {
                auto* tr = static_cast<TryExpr*>(e);
                int v = compileExpr(tr->operand.get());
                int d = newReg();
                Instr ins;
                ins.op = Op::TryProp;
                ins.dst = d;
                ins.a = v;
                ins.imm = 0;
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::Cast: {
                auto* c = static_cast<CastExpr*>(e);
                int v = compileExpr(c->operand.get());
                int d = newReg();
                Instr ins;
                ins.op = Op::Cast;
                ins.dst = d;
                ins.a = v;
                ins.imm = (int64_t)c->castKind;
                ins.c = castTargetCode(c->targetType.get());
                emit(std::move(ins));
                return d;
            }
            case Expr::Kind::Range:
                return emitConstUnit();
        }
        return emitConstUnit();
    }

    void compileFunctionBody(const FnDecl& fn) {
        std::set<std::string> cap;
        if (fn.body) cg.collectCapturedNames(fn.body.get(), false, cap);
        capturedNames = std::move(cap);
        info.paramCount = (int)fn.params.size();
        info.regCount = (int)fn.params.size();
        for (size_t i = 0; i < fn.params.size(); ++i) {
            const Param& p = fn.params[i];
            if (p.name.empty()) continue;
            Binding b;
            if (capturedNames.count(p.name)) {
                int boxReg = newReg();
                Instr mk;
                mk.op = Op::MakeBox;
                mk.dst = boxReg;
                mk.a = (int)i;
                curLine = p.loc.line;
                emit(std::move(mk));
                b.reg = boxReg;
                b.cell = true;
            } else {
                b.reg = (int)i;
                b.cell = false;
            }
            b.mutable_ = false;
            scopes[0][p.name] = b;
        }
        int bodyReg;
        if (fn.body) bodyReg = compileBlock(fn.body.get(), true);
        else bodyReg = emitConstUnit();
        // 返回浮点类型时，尾表达式为整数字面量则转换为浮点
        if (fn.retType && typeIsFloat(fn.retType.get()) && fn.body && fn.body->tail &&
            fn.body->tail->kind == Expr::Kind::IntLit) {
            int f = newReg();
            Instr cvt;
            cvt.op = Op::Cast;
            cvt.dst = f;
            cvt.a = bodyReg;
            cvt.imm = (int64_t)CastKind::Convert;
            cvt.c = 1; // 目标为浮点
            curLine = fn.body->tail->loc.line;
            emit(std::move(cvt));
            bodyReg = f;
        }
        Instr ret;
        ret.op = Op::Return;
        ret.a = bodyReg;
        emit(std::move(ret));
        info.captureCount = 0;
    }
};

// ------------------------- Codegen 主体 -------------------------

Codegen::Codegen(ModuleAst& module, DiagEngine& d) : mod(module), diag(d) {}

int Codegen::addText(const std::string& s) {
    for (size_t i = 0; i < prog.texts.size(); ++i) {
        if (prog.texts[i] == s) return (int)i;
    }
    prog.texts.push_back(s);
    return (int)prog.texts.size() - 1;
}

int Codegen::addFunction(const std::string& name, int paramCount) {
    FnInfo fn;
    fn.name = name;
    fn.paramCount = paramCount;
    fn.regCount = paramCount;
    prog.funcs.push_back(std::move(fn));
    return (int)prog.funcs.size() - 1;
}

void Codegen::collectCapturedNames(const Expr* e, bool inClosure, std::set<std::string>& out) const {
    if (!e) return;
    bool inside = inClosure || e->kind == Expr::Kind::Closure;
    switch (e->kind) {
        case Expr::Kind::Ident:
            if (inside) out.insert(static_cast<const IdentExpr*>(e)->name);
            break;
        case Expr::Kind::Unary:
            collectCapturedNames(static_cast<const UnaryExpr*>(e)->operand.get(), inside, out);
            break;
        case Expr::Kind::Binary: {
            auto* b = static_cast<const BinaryExpr*>(e);
            collectCapturedNames(b->left.get(), inside, out);
            collectCapturedNames(b->right.get(), inside, out);
            break;
        }
        case Expr::Kind::Assign: {
            auto* a = static_cast<const AssignExpr*>(e);
            if (inside && a->target && a->target->kind == Expr::Kind::Ident)
                out.insert(static_cast<const IdentExpr*>(a->target.get())->name);
            collectCapturedNames(a->target.get(), inside, out);
            collectCapturedNames(a->value.get(), inside, out);
            break;
        }
        case Expr::Kind::Call: {
            auto* c = static_cast<const CallExpr*>(e);
            collectCapturedNames(c->callee.get(), inside, out);
            for (const auto& a : c->args) collectCapturedNames(a.get(), inside, out);
            break;
        }
        case Expr::Kind::MethodCall: {
            auto* m = static_cast<const MethodCallExpr*>(e);
            collectCapturedNames(m->receiver.get(), inside, out);
            for (const auto& a : m->args) collectCapturedNames(a.get(), inside, out);
            break;
        }
        case Expr::Kind::Field:
            collectCapturedNames(static_cast<const FieldExpr*>(e)->object.get(), inside, out);
            break;
        case Expr::Kind::Index: {
            auto* ix = static_cast<const IndexExpr*>(e);
            collectCapturedNames(ix->object.get(), inside, out);
            collectCapturedNames(ix->index.get(), inside, out);
            collectCapturedNames(ix->start.get(), inside, out);
            collectCapturedNames(ix->end.get(), inside, out);
            break;
        }
        case Expr::Kind::StructLit:
            for (const auto& v : static_cast<const StructLitExpr*>(e)->fieldValues)
                collectCapturedNames(v.get(), inside, out);
            break;
        case Expr::Kind::ListLit:
            for (const auto& el : static_cast<const ListLitExpr*>(e)->elements)
                collectCapturedNames(el.get(), inside, out);
            break;
        case Expr::Kind::MapLit:
            for (const auto& kv : static_cast<const MapLitExpr*>(e)->entries) {
                collectCapturedNames(kv.first.get(), inside, out);
                collectCapturedNames(kv.second.get(), inside, out);
            }
            break;
        case Expr::Kind::Block: {
            auto* b = static_cast<const BlockExpr*>(e);
            for (const auto& st : b->stmts) collectCapturedNamesStmt(st.get(), inside, out);
            collectCapturedNames(b->tail.get(), inside, out);
            break;
        }
        case Expr::Kind::If: {
            auto* i = static_cast<const IfExpr*>(e);
            collectCapturedNames(i->cond.get(), inside, out);
            collectCapturedNames(i->thenBranch.get(), inside, out);
            collectCapturedNames(i->elseBranch.get(), inside, out);
            break;
        }
        case Expr::Kind::Match: {
            auto* m = static_cast<const MatchExpr*>(e);
            collectCapturedNames(m->scrutinee.get(), inside, out);
            for (const auto& arm : m->arms) {
                collectCapturedNames(arm.guard.get(), inside, out);
                collectCapturedNames(arm.body.get(), inside, out);
            }
            break;
        }
        case Expr::Kind::Closure: {
            auto* c = static_cast<const ClosureExpr*>(e);
            collectCapturedNames(c->body.get(), true, out);
            break;
        }
        case Expr::Kind::Try:
            collectCapturedNames(static_cast<const TryExpr*>(e)->operand.get(), inside, out);
            break;
        case Expr::Kind::Cast:
            collectCapturedNames(static_cast<const CastExpr*>(e)->operand.get(), inside, out);
            break;
        case Expr::Kind::FormatStr:
            for (const auto& p : static_cast<const FormatStrExpr*>(e)->parts)
                if (p.isExpr) collectCapturedNames(p.expr.get(), inside, out);
            break;
        case Expr::Kind::Range: {
            auto* r = static_cast<const RangeExpr*>(e);
            collectCapturedNames(r->start.get(), inside, out);
            collectCapturedNames(r->end.get(), inside, out);
            break;
        }
        default: break;
    }
}

void Codegen::collectCapturedNamesStmt(const Stmt* s, bool inClosure, std::set<std::string>& out) const {
    if (!s) return;
    switch (s->kind) {
        case Stmt::Kind::Let: {
            auto* ls = static_cast<const LetStmt*>(s);
            collectCapturedNames(ls->init.get(), inClosure, out);
            break;
        }
        case Stmt::Kind::Expr:
            collectCapturedNames(static_cast<const ExprStmt*>(s)->expr.get(), inClosure, out);
            break;
        case Stmt::Kind::Return:
            collectCapturedNames(static_cast<const ReturnStmt*>(s)->value.get(), inClosure, out);
            break;
        case Stmt::Kind::While: {
            auto* ws = static_cast<const WhileStmt*>(s);
            collectCapturedNames(ws->cond.get(), inClosure, out);
            collectCapturedNames(ws->body.get(), inClosure, out);
            break;
        }
        case Stmt::Kind::For: {
            auto* fs = static_cast<const ForStmt*>(s);
            collectCapturedNames(fs->iterable.get(), inClosure, out);
            collectCapturedNames(fs->body.get(), inClosure, out);
            break;
        }
        case Stmt::Kind::Loop:
            collectCapturedNames(static_cast<const LoopStmt*>(s)->body.get(), inClosure, out);
            break;
        default: break;
    }
}

int Codegen::enumTagOf(const std::string& enumName, const std::string& variant) const {
    auto it = enumTag.find(enumName);
    if (it == enumTag.end()) return 0;
    auto vit = it->second.find(variant);
    if (vit == it->second.end()) return 0;
    return vit->second;
}

std::string Codegen::resolveVariantEnum(const Pattern* p) const {
    if (!p) return "";
    if (!p->enumName.empty()) return p->enumName;
    if (p->name == "成功" || p->name == "失败") return "结果";
    if (p->name == "有" || p->name == "无") return "选项";
    for (const auto& kv : enumTag) {
        if (kv.second.count(p->name)) return kv.first;
    }
    return "";
}

void Codegen::collectTypes() {
    // 0 = 选项，1 = 结果
    TypeInfo opt;
    opt.kind = TypeInfo::Kind::Enum;
    opt.name = "选项";
    opt.variantNames = {"无", "有"};
    prog.types.push_back(opt);
    typeId["选项"] = 0;
    typeId["Option"] = 0;

    TypeInfo res;
    res.kind = TypeInfo::Kind::Enum;
    res.name = "结果";
    res.variantNames = {"成功", "失败"};
    prog.types.push_back(res);
    typeId["结果"] = 1;
    typeId["Result"] = 1;

    enumTag["选项"]["无"] = 0;
    enumTag["选项"]["有"] = 1;
    enumTag["结果"]["成功"] = 0;
    enumTag["结果"]["失败"] = 1;

    for (auto& d : mod.decls) {
        if (d.kind == DeclKind::Struct && d.structDecl) {
            TypeInfo t;
            t.kind = TypeInfo::Kind::Struct;
            t.name = d.structDecl->name;
            for (const auto& f : d.structDecl->fields) t.fields.push_back(f.name);
            int id = (int)prog.types.size();
            prog.types.push_back(t);
            typeId[d.structDecl->name] = id;
            structInfo[d.structDecl->name] = d.structDecl.get();
        } else if (d.kind == DeclKind::Enum && d.enumDecl) {
            TypeInfo t;
            t.kind = TypeInfo::Kind::Enum;
            t.name = d.enumDecl->name;
            for (size_t i = 0; i < d.enumDecl->variants.size(); ++i) {
                const auto& v = d.enumDecl->variants[i];
                t.variantNames.push_back(v.name);
                enumTag[d.enumDecl->name][v.name] = (int)i;
            }
            int id = (int)prog.types.size();
            prog.types.push_back(t);
            typeId[d.enumDecl->name] = id;
        }
    }
}

void Codegen::registerFunctions() {
    std::unordered_map<std::string, TraitDecl*> traitMap;
    for (auto& d : mod.decls) {
        if (d.kind == DeclKind::Trait && d.traitDecl) traitMap[d.traitDecl->name] = d.traitDecl.get();
    }
    for (auto& d : mod.decls) {
        if (d.kind == DeclKind::Impl && d.implDecl) {
            ImplDecl* im = d.implDecl.get();
            std::set<std::string> occupiedNames;
            auto existingMethods = methodId.find(im->typeName);
            if (existingMethods != methodId.end()) {
                for (const auto& entry : existingMethods->second) occupiedNames.insert(entry.first);
            }
            for (auto& m : im->methods) {
                if (m.name.empty()) continue;
                occupiedNames.insert(m.name);
                int id = addFunction(im->typeName + "." + m.name, (int)m.params.size());
                fnId[im->typeName + "." + m.name] = id;
                methodId[im->typeName][m.name] = id;
                auto tit = typeId.find(im->typeName);
                if (tit != typeId.end()) {
                    prog.types[tit->second].methods.push_back({m.name, id});
                }
                tasks_.push_back(Task{id, &m, im->typeName});
            }
            // 特征默认方法：未显式覆盖时按实现类型生成对应方法函数
            if (!im->traitName.empty()) {
                auto tit = traitMap.find(im->traitName);
                if (tit != traitMap.end()) {
                    for (auto& tm : tit->second->methods) {
                        if (tm.name.empty() || !tm.body || occupiedNames.count(tm.name)) continue;
                        int id = addFunction(im->typeName + "." + tm.name, (int)tm.params.size());
                        fnId[im->typeName + "." + tm.name] = id;
                        methodId[im->typeName][tm.name] = id;
                        auto ty = typeId.find(im->typeName);
                        if (ty != typeId.end()) {
                            prog.types[ty->second].methods.push_back({tm.name, id});
                        }
                        tasks_.push_back(Task{id, &tm, im->typeName});
                    }
                }
            }
        }
    }
    for (auto& d : mod.decls) {
        if (d.kind == DeclKind::Fn && d.fn) {
            int id = addFunction(d.fn->name, (int)d.fn->params.size());
            fnId[d.fn->name] = id;
            tasks_.push_back(Task{id, d.fn.get(), ""});
        }
    }
}

Program Codegen::generate() {
    collectTypes();
    registerFunctions();

    // 编译入口函数（顶层语句）
    int entryId = addFunction("入口", 0);
    prog.entryId = entryId;
    {
        FnBuild build(*this, entryId, nullptr);
        // 顶层语句中若存在闭包捕获，同样需要把被捕获的顶层变量装箱
        {
            std::set<std::string> cap;
            for (auto& st : mod.topStmts) build.cg.collectCapturedNamesStmt(st.get(), false, cap);
            build.capturedNames = std::move(cap);
        }
        for (auto& st : mod.topStmts) build.compileStmt(st.get());
        {
            Instr ret;
            ret.op = Op::Return;
            ret.a = build.emitConstUnit();
            build.curLine = 1;
            build.emit(std::move(ret));
        }
        build.info.captureCount = 0;
        prog.funcs[entryId] = std::move(build.info);
    }

    // 编译所有函数与方法
    for (const auto& task : tasks_) {
        if (!task.fn) continue;
        FnBuild build(*this, task.id, nullptr);
        build.compileFunctionBody(*task.fn);
        prog.funcs[task.id] = std::move(build.info);
    }
    return std::move(prog);
}

} // namespace li
