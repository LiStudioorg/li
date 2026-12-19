// 抽象语法树定义：表达式、语句、类型、模式与顶层声明。
#pragma once

#include "common.hpp"
#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace li {

struct Expr;
struct BlockExpr;
struct TypeNode;
struct Pattern;
struct Stmt;

using ExprPtr = std::unique_ptr<Expr>;
using TypePtr = std::unique_ptr<TypeNode>;
using PatPtr = std::unique_ptr<Pattern>;
using StmtPtr = std::unique_ptr<Stmt>;

// 二元运算符（涵盖比较、逻辑与位运算）
enum class BinOp {
    Add, Sub, Mul, Div, Mod,
    BitAnd, BitOr, BitXor, Shl, Shr,
    Eq, Ne, Lt, Le, Gt, Ge,
    And, Or
};

// 一元运算符
enum class UnaryOp { Neg, Not, BitNot };

// 赋值运算符
enum class AssignOp {
    Assign, Add, Sub, Mul, Div, Mod,
    BitAnd, BitOr, BitXor, Shl, Shr
};

// 类型转换类别：转为 / 扩展为 / 截断为 / 检查转为 / 尝试转换
enum class CastKind { Convert, Extend, Truncate, Check, Try };

// 顶层声明类别
enum class DeclKind { Fn, Struct, Enum, Trait, Impl, Import };

// 类型语法节点
struct TypeNode {
    enum class Kind { Named, Array, Function, Dynamic };
    Kind kind = Kind::Named;
    std::string name;                 // Named / Dynamic 的特征名
    std::vector<TypePtr> args;        // 泛型实参 / 函数参数类型
    std::unique_ptr<TypeNode> ret;    // 函数返回类型
    int64_t arraySize = -1;           // 固定数组长度，-1 表示常量表达式未求值或未知
    std::string arraySizeText;        // 数组长度原文（用于常量参数/常量表达式）
    SourceLoc loc;
};

// 函数参数 / 结构体字段
struct Param {
    std::string name;
    TypePtr type;   // 可省略（闭包参数推断）
    SourceLoc loc;
};

struct StructField {
    std::string name;
    TypePtr type;
    SourceLoc loc;
};

// 格式字符串片段
struct FormatPart {
    bool isExpr = false;
    std::string text;     // 字面文本片段
    ExprPtr expr;         // 插值表达式
    std::string spec;     // 格式说明符原文，例如 "宽度=8,对齐=右"
    SourceLoc loc;
};

// 表达式节点
struct Expr {
    enum class Kind {
        IntLit, FloatLit, BoolLit, CharLit, TextLit, FormatStr,
        Ident, NoneLit, Unary, Binary, Assign,
        Call, MethodCall, Field, Index, StructLit, ListLit, MapLit,
        Block, If, Match, Closure, Try, Cast, Range
    };
    Kind kind;
    SourceLoc loc;
    explicit Expr(Kind k, SourceLoc l) : kind(k), loc(l) {}
    virtual ~Expr() = default;
};

struct IntLitExpr : Expr {
    int64_t value;
    IntLitExpr(SourceLoc l, int64_t v) : Expr(Kind::IntLit, l), value(v) {}
};
struct FloatLitExpr : Expr {
    double value;
    FloatLitExpr(SourceLoc l, double v) : Expr(Kind::FloatLit, l), value(v) {}
};
struct BoolLitExpr : Expr {
    bool value;
    BoolLitExpr(SourceLoc l, bool v) : Expr(Kind::BoolLit, l), value(v) {}
};
struct CharLitExpr : Expr {
    uint32_t value;
    CharLitExpr(SourceLoc l, uint32_t v) : Expr(Kind::CharLit, l), value(v) {}
};
struct TextLitExpr : Expr {
    std::string value;
    TextLitExpr(SourceLoc l, std::string v) : Expr(Kind::TextLit, l), value(std::move(v)) {}
};
struct FormatStrExpr : Expr {
    std::vector<FormatPart> parts;
    explicit FormatStrExpr(SourceLoc l) : Expr(Kind::FormatStr, l) {}
};
struct IdentExpr : Expr {
    std::string name;
    IdentExpr(SourceLoc l, std::string n) : Expr(Kind::Ident, l), name(std::move(n)) {}
};
struct NoneLitExpr : Expr {
    explicit NoneLitExpr(SourceLoc l) : Expr(Kind::NoneLit, l) {}
};
struct UnaryExpr : Expr {
    UnaryOp op;
    ExprPtr operand;
    UnaryExpr(SourceLoc l, UnaryOp o, ExprPtr e)
        : Expr(Kind::Unary, l), op(o), operand(std::move(e)) {}
};
struct BinaryExpr : Expr {
    BinOp op;
    ExprPtr left;
    ExprPtr right;
    BinaryExpr(SourceLoc l, BinOp o, ExprPtr a, ExprPtr b)
        : Expr(Kind::Binary, l), op(o), left(std::move(a)), right(std::move(b)) {}
};
struct AssignExpr : Expr {
    AssignOp op;
    ExprPtr target;
    ExprPtr value;
    AssignExpr(SourceLoc l, AssignOp o, ExprPtr t, ExprPtr v)
        : Expr(Kind::Assign, l), op(o), target(std::move(t)), value(std::move(v)) {}
};
struct CallExpr : Expr {
    ExprPtr callee;
    std::vector<ExprPtr> args;
    explicit CallExpr(SourceLoc l) : Expr(Kind::Call, l) {}
};
struct MethodCallExpr : Expr {
    ExprPtr receiver;
    std::string method;
    SourceLoc methodLoc;
    std::vector<ExprPtr> args;
    explicit MethodCallExpr(SourceLoc l) : Expr(Kind::MethodCall, l) {}
};
struct FieldExpr : Expr {
    ExprPtr object;
    std::string field;
    SourceLoc fieldLoc;
    explicit FieldExpr(SourceLoc l) : Expr(Kind::Field, l) {}
};
struct IndexExpr : Expr {
    ExprPtr object;
    bool isRange = false;
    ExprPtr index;       // 单索引
    ExprPtr start;       // 范围起点，可为空
    ExprPtr end;         // 范围终点，可为空
    explicit IndexExpr(SourceLoc l) : Expr(Kind::Index, l) {}
};
struct StructLitExpr : Expr {
    std::string typeName;
    std::string moduleAlias;   // 模块限定构造：别名.结构 { ... }，解析后清空
    std::vector<std::pair<std::string, SourceLoc>> fieldNames;
    std::vector<ExprPtr> fieldValues;
    SourceLoc typeLoc;
    explicit StructLitExpr(SourceLoc l) : Expr(Kind::StructLit, l) {}
};
struct ListLitExpr : Expr {
    std::vector<ExprPtr> elements;
    explicit ListLitExpr(SourceLoc l) : Expr(Kind::ListLit, l) {}
};
struct MapLitExpr : Expr {
    std::vector<std::pair<ExprPtr, ExprPtr>> entries;
    explicit MapLitExpr(SourceLoc l) : Expr(Kind::MapLit, l) {}
};
struct BlockExpr : Expr {
    std::vector<StmtPtr> stmts;   // 不含尾表达式
    ExprPtr tail;                 // 尾表达式（可为空，表示 无）
    explicit BlockExpr(SourceLoc l) : Expr(Kind::Block, l) {}
};
struct IfExpr : Expr {
    ExprPtr cond;
    ExprPtr thenBranch;   // 恒为 BlockExpr
    ExprPtr elseBranch;   // BlockExpr 或 IfExpr，可为空
    explicit IfExpr(SourceLoc l) : Expr(Kind::If, l) {}
};
struct MatchArm {
    PatPtr pattern;
    ExprPtr guard;   // 如果 守卫，可为空
    ExprPtr body;    // 表达式或 BlockExpr
    SourceLoc loc;
};
struct MatchExpr : Expr {
    ExprPtr scrutinee;
    std::vector<MatchArm> arms;
    explicit MatchExpr(SourceLoc l) : Expr(Kind::Match, l) {}
};
enum class ClosureKind { Fn, FnMut, FnOnce };
struct ClosureExpr : Expr {
    ClosureKind closureKind = ClosureKind::Fn;
    std::vector<Param> params;
    TypePtr retType;
    ExprPtr body;   // 通常为 BlockExpr
    explicit ClosureExpr(SourceLoc l) : Expr(Kind::Closure, l) {}
};
struct TryExpr : Expr {
    ExprPtr operand;
    TryExpr(SourceLoc l, ExprPtr e) : Expr(Kind::Try, l), operand(std::move(e)) {}
};
struct CastExpr : Expr {
    CastKind castKind;
    ExprPtr operand;
    TypePtr targetType;
    CastExpr(SourceLoc l, CastKind c, ExprPtr e, TypePtr t)
        : Expr(Kind::Cast, l), castKind(c), operand(std::move(e)), targetType(std::move(t)) {}
};
struct RangeExpr : Expr {
    ExprPtr start;
    ExprPtr end;
    RangeExpr(SourceLoc l, ExprPtr s, ExprPtr e)
        : Expr(Kind::Range, l), start(std::move(s)), end(std::move(e)) {}
};

// 模式节点
struct Pattern {
    enum class Kind { Wildcard, Binding, Literal, Variant, Struct, Or };
    std::string moduleAlias;   // 模块限定枚举模式：别名.枚举.变体
    Kind kind = Kind::Wildcard;
    SourceLoc loc;
    std::string name;          // Binding 名 / Variant 名
    std::string enumName;      // Variant 的限定枚举名（可空）
    ExprPtr literal;           // 字面量模式
    std::vector<PatPtr> sub;   // Variant 负载子模式 / Or 分支
    std::vector<std::pair<std::string, PatPtr>> fields; // 结构体解构字段
    bool hasRest = false;      // 结构体模式中的 ..
    std::unique_ptr<Pattern> inner; // 绑定修饰 变量 @ 模式
};

// 语句节点
struct Stmt {
    enum class Kind { Let, Expr, Return, While, For, Loop, Break, Continue };
    Kind kind;
    SourceLoc loc;
    std::string inlineOwner;   // 内联模块顶层语句所属模块名（空表示文件顶层）
    explicit Stmt(Kind k, SourceLoc l) : kind(k), loc(l) {}
    virtual ~Stmt() = default;
};
struct LetStmt : Stmt {
    std::string name;
    TypePtr type;
    ExprPtr init;
    bool mutable_ = false;
    bool isConst = false;
    bool isShadow = false;
    LetStmt(SourceLoc l) : Stmt(Kind::Let, l) {}
};
struct ExprStmt : Stmt {
    ExprPtr expr;
    explicit ExprStmt(SourceLoc l, ExprPtr e) : Stmt(Kind::Expr, l), expr(std::move(e)) {}
};
struct ReturnStmt : Stmt {
    ExprPtr value;
    ReturnStmt(SourceLoc l, ExprPtr v) : Stmt(Kind::Return, l), value(std::move(v)) {}
};
struct WhileStmt : Stmt {
    ExprPtr cond;
    std::unique_ptr<BlockExpr> body;
    WhileStmt(SourceLoc l) : Stmt(Kind::While, l) {}
};
struct ForStmt : Stmt {
    std::string varName;
    SourceLoc varLoc;
    ExprPtr iterable;
    std::unique_ptr<BlockExpr> body;
    ForStmt(SourceLoc l) : Stmt(Kind::For, l) {}
};
struct LoopStmt : Stmt {
    std::unique_ptr<BlockExpr> body;
    LoopStmt(SourceLoc l) : Stmt(Kind::Loop, l) {}
};
struct BreakStmt : Stmt {
    explicit BreakStmt(SourceLoc l) : Stmt(Kind::Break, l) {}
};
struct ContinueStmt : Stmt {
    explicit ContinueStmt(SourceLoc l) : Stmt(Kind::Continue, l) {}
};

// 顶层声明
struct FnDecl {
    std::string name;
    SourceLoc nameLoc;
    SourceLoc loc;
    std::vector<std::string> generics;
    std::vector<Param> params;
    TypePtr retType;
    std::unique_ptr<BlockExpr> body;
    bool isUnsafe = false;
    bool isConst = false;
    bool isPub = false;
};

struct StructDecl {
    std::string name;
    SourceLoc loc;
    std::vector<std::string> generics;
    std::vector<StructField> fields;
    bool isPub = false;
};

struct EnumVariantDecl {
    std::string name;
    SourceLoc loc;
    std::vector<TypePtr> fields;
};

struct EnumDecl {
    std::string name;
    SourceLoc loc;
    std::vector<std::string> generics;
    std::vector<EnumVariantDecl> variants;
    bool isPub = false;
};

struct TraitDecl {
    std::string name;
    SourceLoc loc;
    std::vector<FnDecl> methods;
    bool isPub = false;
};

struct ImplDecl {
    std::string traitName;   // 可为空（固有实现）
    std::string typeName;
    SourceLoc loc;
    std::vector<std::string> generics;
    std::vector<FnDecl> methods;
};

struct ImportDecl {
    std::vector<std::string> path;
    std::string alias;
    std::vector<std::string> names;
    bool glob = false;
    bool reexport = false;
    SourceLoc loc;
};

struct Decl {
    DeclKind kind;
    SourceLoc loc;
    std::string inlineOwner;   // 内联模块声明所属模块名（空表示文件顶层）
    std::shared_ptr<FnDecl> fn;
    std::shared_ptr<StructDecl> structDecl;
    std::shared_ptr<EnumDecl> enumDecl;
    std::shared_ptr<TraitDecl> traitDecl;
    std::shared_ptr<ImplDecl> implDecl;
    std::shared_ptr<ImportDecl> importDecl;
};

// 一个源文件解析后的模块
struct InlineModuleMeta {
    std::string name;
    std::map<std::string, std::string> symbols;   // 原名称 -> 内部唯一名
    std::map<std::string, std::string> exports;   // 公开成员 原名称 -> 内部唯一名
};

struct ModuleAst {
    std::vector<Decl> decls;
    std::vector<StmtPtr> topStmts;   // 可执行文件顶层语句（按源码顺序）
    std::vector<InlineModuleMeta> inlineModules;
};

} // namespace li
