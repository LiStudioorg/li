// 词法分析器：中文关键字与英文关键字并存，半角标点为主并容忍全角标点。
#pragma once

#include "common.hpp"
#include <cstdint>
#include <string>
#include <vector>

namespace li {

// 词法单元类别
enum class TK : uint16_t {
    End = 0,
    Ident,
    Int,
    Float,
    String,
    Char,

    // 硬关键字（中英文等价）
    KwFn,        // 定义 / fn
    KwStruct,    // 结构 / struct
    KwEnum,      // 枚举 / enum
    KwTrait,     // 特征 / trait
    KwImpl,      // 实现 / impl
    KwMod,       // 模块 / mod
    KwImport,    // 导入 / import
    KwPub,       // 公开 / pub
    KwCratePub,  // 包内公开
    KwLet,       // 设 / let
    KwMut,       // 可变 / mut
    KwConst,     // 常量 / const
    KwIf,        // 如果 / if
    KwElse,      // 否则 / else
    KwMatch,     // 匹配 / match
    KwWhile,     // 当 / while
    KwLoop,      // 循环 / loop
    KwReturn,    // 返回 / return
    KwContinue,  // 继续 / continue
    KwBreak,     // 跳出 / break
    KwFor,       // 对 (for-in 遍历)
    KwIn,        // 在 (for-in 遍历)
    KwTrue,      // 真 / true
    KwFalse,     // 假 / false
    KwSelf,      // 自身 / self
    KwType,      // 类型 / type
    KwWhere,     // 其中 / where
    KwAs,        // 为 / as
    KwIs,        // 是
    KwUnsafe,    // 不安全 / unsafe
    KwExtern,    // 外部 / extern
    KwAsync,     // 异步 / async
    KwAwait,     // 等待 / await
    KwAnd,       // 且
    KwOr,        // 或

    // 标点与运算符
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    Comma, Semi, Colon, Dot, DotDot, Arrow, FatArrow, Question, At, Pipe,
    Plus, Minus, Star, Slash, Percent, Amp, PipePipe, Caret, Bang, Tilde,
    Lt, Gt, Le, Ge, EqEq, NotEq, Shl, Shr, AndAnd, Eq,
    PlusEq, MinusEq, StarEq, SlashEq, PercentEq, AmpEq, PipeEq, CaretEq,
    ShlEq, ShrEq,
    Underscore
};

// 词法单元
struct Token {
    TK kind = TK::End;
    std::string text;     // 标识符/原始词素
    SourceLoc loc;
    int64_t intVal = 0;
    double floatVal = 0.0;
    uint32_t charVal = 0;
    std::string strVal;   // 字符串解码后的内容（保留插值花括号）
};

// 词法错误通过 DiagEngine 记录，并尽量继续扫描
class Lexer {
public:
    Lexer(const std::string& src, DiagEngine& diag, int fileId = 0);
    // 扫描整个源文件，返回以 End 结尾的词法单元序列
    std::vector<Token> scanAll();
    // 扫描单个词法单元，供插值表达式片段复用
    Token next();

private:
    const std::string& src_;
    DiagEngine& diag_;
    size_t pos_ = 0;
    int line_ = 1;
    int col_ = 1;
    int fileId_ = 0;

    bool eof() const { return pos_ >= src_.size(); }
    unsigned char peek(size_t ahead = 0) const;
    void advanceByte();
    SourceLoc curLoc() const { return SourceLoc{line_, col_, pos_, fileId_}; }
    bool startsWith(const char* s) const;
    bool consume(const char* s);

    void skipSpaceAndComments();
    Token lexIdentOrKeyword();
    Token lexNumber();
    Token lexString(char quote);
    Token lexChar();
    Token make(TK k, size_t startPos, SourceLoc loc, const std::string& raw);
    // 尝试匹配全角标点或运算符
    bool tryPunct(Token& out);
};

} // namespace li
