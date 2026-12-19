// 词法分析实现
#include "lexer.hpp"
#include <unordered_map>

namespace li {

namespace {

// 硬关键字表：中文与英文别名映射到同一类别
const std::unordered_map<std::string, TK>& keywordTable() {
    static const std::unordered_map<std::string, TK> table = {
        {"定义", TK::KwFn}, {"fn", TK::KwFn},
        {"结构", TK::KwStruct}, {"struct", TK::KwStruct},
        {"枚举", TK::KwEnum}, {"enum", TK::KwEnum},
        {"特征", TK::KwTrait}, {"trait", TK::KwTrait},
        {"实现", TK::KwImpl}, {"impl", TK::KwImpl},
        {"模块", TK::KwMod}, {"mod", TK::KwMod},
        {"导入", TK::KwImport}, {"import", TK::KwImport},
        {"公开", TK::KwPub}, {"pub", TK::KwPub},
        {"包内公开", TK::KwCratePub},
        {"设", TK::KwLet}, {"let", TK::KwLet},
        {"可变", TK::KwMut}, {"mut", TK::KwMut},
        {"常量", TK::KwConst}, {"const", TK::KwConst},
        {"如果", TK::KwIf}, {"if", TK::KwIf},
        {"否则", TK::KwElse}, {"else", TK::KwElse},
        {"匹配", TK::KwMatch}, {"match", TK::KwMatch},
        {"当", TK::KwWhile}, {"while", TK::KwWhile},
        {"循环", TK::KwLoop}, {"loop", TK::KwLoop},
        {"返回", TK::KwReturn}, {"return", TK::KwReturn},
        {"继续", TK::KwContinue}, {"continue", TK::KwContinue},
        {"跳出", TK::KwBreak}, {"break", TK::KwBreak},
        {"对", TK::KwFor}, {"for", TK::KwFor},
        {"在", TK::KwIn}, {"in", TK::KwIn},
        {"真", TK::KwTrue}, {"true", TK::KwTrue},
        {"假", TK::KwFalse}, {"false", TK::KwFalse},
        {"自身", TK::KwSelf}, {"self", TK::KwSelf},
        {"类型", TK::KwType}, {"type", TK::KwType},
        {"其中", TK::KwWhere}, {"where", TK::KwWhere},
        {"为", TK::KwAs}, {"as", TK::KwAs},
        {"是", TK::KwIs},
        {"不安全", TK::KwUnsafe}, {"unsafe", TK::KwUnsafe},
        {"外部", TK::KwExtern}, {"extern", TK::KwExtern},
        {"异步", TK::KwAsync}, {"async", TK::KwAsync},
        {"等待", TK::KwAwait}, {"await", TK::KwAwait},
        {"且", TK::KwAnd},
        {"或", TK::KwOr},
    };
    return table;
}

bool isAsciiLetter(unsigned char c) {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
}
bool isAsciiDigit(unsigned char c) { return c >= '0' && c <= '9'; }
bool isHexDigit(unsigned char c) {
    return isAsciiDigit(c) || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
}

// 读取下一个 UTF-8 码点（不移动位置）
uint32_t peekCodepoint(const std::string& s, size_t pos, size_t& len) {
    if (pos >= s.size()) { len = 0; return 0; }
    unsigned char c = (unsigned char)s[pos];
    if (c < 0x80) { len = 1; return c; }
    if ((c >> 5) == 0x6) len = 2;
    else if ((c >> 4) == 0xE) len = 3;
    else if ((c >> 3) == 0x1E) len = 4;
    else { len = 1; return 0xFFFD; }
    if (pos + len > s.size()) { len = 1; return 0xFFFD; }
    uint32_t cp = c & (0xFF >> (len + 1));
    for (size_t i = 1; i < len; ++i) {
        unsigned char cc = (unsigned char)s[pos + i];
        if ((cc >> 6) != 0x2) { len = 1; return 0xFFFD; }
        cp = (cp << 6) | (cc & 0x3F);
    }
    return cp;
}

// 全角标点集合：这些码点不参与标识符，而是由标点扫描器处理
bool isWidePunctCp(uint32_t cp) {
    switch (cp) {
        case 0xFF08: case 0xFF09: // （）
        case 0xFF5B: case 0xFF5D: // ｛｝
        case 0xFF3B: case 0xFF3D: // ［］
        case 0x3010: case 0x3011: // 【】
        case 0xFF0C: case 0xFF1B: case 0xFF1A: // ，；：
        case 0x3002: case 0xFF1F: case 0xFF01: // 。？！
        case 0xFF1D: case 0xFF1C: case 0xFF1E: // ＝＜＞
        case 0xFF0B: case 0xFF0D: case 0xFF0A: // ＋－＊
        case 0xFF0F: case 0xFF05: case 0xFF06: // ／％＆
        case 0xFF5C: case 0xFF3E: case 0xFF5E: // ｜＾～
        case 0x201C: case 0x201D: // “”
        case 0x3000: // 全角空格
            return true;
        default:
            return false;
    }
}

bool isIdentStartCp(uint32_t cp) {
    if (cp == '_') return true;
    if (cp < 0x80) return isAsciiLetter((unsigned char)cp);
    // 非 ASCII 码点统一视作 Unicode 字母，不做中文分词；全角标点除外
    return cp != 0xFFFD && !isWidePunctCp(cp);
}

bool isIdentContinueCp(uint32_t cp) {
    if (cp == '_') return true;
    if (cp < 0x80) return isAsciiLetter((unsigned char)cp) || isAsciiDigit((unsigned char)cp);
    return cp != 0xFFFD && !isWidePunctCp(cp);
}

} // namespace

Lexer::Lexer(const std::string& src, DiagEngine& diag, int fileId)
    : src_(src), diag_(diag), fileId_(fileId) {}

unsigned char Lexer::peek(size_t ahead) const {
    if (pos_ + ahead >= src_.size()) return 0;
    return (unsigned char)src_[pos_ + ahead];
}

void Lexer::advanceByte() {
    if (pos_ >= src_.size()) return;
    unsigned char c = (unsigned char)src_[pos_];
    ++pos_;
    if (c == '\n') {
        ++line_;
        col_ = 1;
    } else {
        // UTF-8 续字节不增加列号，列号按码点计数
        if ((c & 0xC0) != 0x80) ++col_;
    }
}

bool Lexer::startsWith(const char* s) const {
    size_t n = std::strlen(s);
    if (pos_ + n > src_.size()) return false;
    return src_.compare(pos_, n, s) == 0;
}

bool Lexer::consume(const char* s) {
    if (!startsWith(s)) return false;
    size_t n = std::strlen(s);
    for (size_t i = 0; i < n; ++i) advanceByte();
    return true;
}

Token Lexer::make(TK k, size_t startPos, SourceLoc loc, const std::string& raw) {
    Token t;
    t.kind = k;
    t.loc = loc;
    t.text = raw.empty() ? src_.substr(startPos, pos_ - startPos) : raw;
    return t;
}

void Lexer::skipSpaceAndComments() {
    for (;;) {
        while (!eof()) {
            unsigned char c = peek();
            if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
                advanceByte();
            } else if (startsWith("\xEF\xBB\xBF")) {
                // 跳过 UTF-8 BOM
                advanceByte(); advanceByte(); advanceByte();
            } else if (startsWith("\xE3\x80\x80")) {
                // 全角空格 U+3000 容错
                advanceByte(); advanceByte(); advanceByte();
            } else {
                break;
            }
        }
        if (startsWith("//")) {
            while (!eof() && peek() != '\n') advanceByte();
            continue;
        }
        if (startsWith("/*")) {
            SourceLoc start = curLoc();
            advanceByte(); advanceByte();
            int depth = 1;
            while (!eof() && depth > 0) {
                if (startsWith("/*")) { advanceByte(); advanceByte(); ++depth; }
                else if (startsWith("*/")) { advanceByte(); advanceByte(); --depth; }
                else advanceByte();
            }
            if (depth > 0) diag_.error("李E1005", start, "块注释未闭合");
            continue;
        }
        break;
    }
}

Token Lexer::lexIdentOrKeyword() {
    SourceLoc loc = curLoc();
    size_t start = pos_;
    size_t len = 0;
    uint32_t cp = peekCodepoint(src_, pos_, len);
    (void)cp;
    // 读取首个码点
    for (size_t i = 0; i < len; ++i) advanceByte();
    while (!eof()) {
        size_t l2 = 0;
        uint32_t c2 = peekCodepoint(src_, pos_, l2);
        if (!isIdentContinueCp(c2)) break;
        for (size_t i = 0; i < l2; ++i) advanceByte();
    }
    std::string raw = src_.substr(start, pos_ - start);
    if (raw == "_") {
        Token t = make(TK::Underscore, start, loc, raw);
        return t;
    }
    auto it = keywordTable().find(raw);
    if (it != keywordTable().end()) {
        Token t = make(it->second, start, loc, raw);
        return t;
    }
    Token t = make(TK::Ident, start, loc, raw);
    return t;
}

Token Lexer::lexNumber() {
    SourceLoc loc = curLoc();
    size_t start = pos_;
    bool isFloat = false;
    if (startsWith("0x") || startsWith("0X")) {
        advanceByte(); advanceByte();
        while (isHexDigit(peek())) advanceByte();
    } else if (startsWith("0b") || startsWith("0B")) {
        advanceByte(); advanceByte();
        while (peek() == '0' || peek() == '1' || peek() == '_') advanceByte();
    } else if (startsWith("0o") || startsWith("0O")) {
        advanceByte(); advanceByte();
        while ((peek() >= '0' && peek() <= '7') || peek() == '_') advanceByte();
    } else {
        while (isAsciiDigit(peek()) || peek() == '_') advanceByte();
        if (peek() == '.' && isAsciiDigit(peek(1))) {
            isFloat = true;
            advanceByte();
            while (isAsciiDigit(peek()) || peek() == '_') advanceByte();
        }
        if (peek() == 'e' || peek() == 'E') {
            isFloat = true;
            advanceByte();
            if (peek() == '+' || peek() == '-') advanceByte();
            while (isAsciiDigit(peek()) || peek() == '_') advanceByte();
        }
    }
    std::string raw = src_.substr(start, pos_ - start);
    // 去掉数字分隔下划线
    std::string clean;
    for (char c : raw) if (c != '_') clean.push_back(c);
    Token t;
    t.loc = loc;
    t.text = raw;
    if (isFloat) {
        t.kind = TK::Float;
        // 手动解析浮点，避免依赖会抛异常的标准库转换
        double v = 0.0;
        size_t i = 0;
        while (i < clean.size() && isAsciiDigit(clean[i])) {
            v = v * 10.0 + (clean[i] - '0');
            ++i;
        }
        if (i < clean.size() && clean[i] == '.') {
            ++i;
            double frac = 0.1;
            while (i < clean.size() && isAsciiDigit(clean[i])) {
                v += (clean[i] - '0') * frac;
                frac *= 0.1;
                ++i;
            }
        }
        if (i < clean.size() && (clean[i] == 'e' || clean[i] == 'E')) {
            ++i;
            int sign = 1;
            if (i < clean.size() && (clean[i] == '+' || clean[i] == '-')) {
                if (clean[i] == '-') sign = -1;
                ++i;
            }
            int exp = 0;
            while (i < clean.size() && isAsciiDigit(clean[i])) {
                exp = exp * 10 + (clean[i] - '0');
                ++i;
            }
            for (int k = 0; k < exp; ++k) v *= (sign > 0 ? 10.0 : 0.1);
        }
        t.floatVal = v;
    } else {
        t.kind = TK::Int;
        uint64_t v = 0;
        bool ok = true;
        if (clean.size() > 2 && clean[0] == '0' && (clean[1] == 'x' || clean[1] == 'X')) {
            for (size_t i = 2; i < clean.size(); ++i) {
                char c = clean[i];
                uint64_t d = 0;
                if (c >= '0' && c <= '9') d = (uint64_t)(c - '0');
                else if (c >= 'a' && c <= 'f') d = (uint64_t)(c - 'a' + 10);
                else if (c >= 'A' && c <= 'F') d = (uint64_t)(c - 'A' + 10);
                else { ok = false; break; }
                v = v * 16 + d;
            }
        } else if (clean.size() > 2 && clean[0] == '0' && (clean[1] == 'b' || clean[1] == 'B')) {
            for (size_t i = 2; i < clean.size(); ++i) v = v * 2 + (uint64_t)(clean[i] - '0');
        } else if (clean.size() > 2 && clean[0] == '0' && (clean[1] == 'o' || clean[1] == 'O')) {
            for (size_t i = 2; i < clean.size(); ++i) v = v * 8 + (uint64_t)(clean[i] - '0');
        } else {
            for (char c : clean) {
                if (!isAsciiDigit((unsigned char)c)) { ok = false; break; }
                v = v * 10 + (uint64_t)(c - '0');
            }
        }
        if (!ok) diag_.error("李E1002", loc, "无效的整数字面量 '" + raw + "'");
        t.intVal = (int64_t)v;
    }
    return t;
}

Token Lexer::lexString(char quote) {
    SourceLoc loc = curLoc();
    size_t start = pos_;
    (void)quote;
    advanceByte(); // 跳过起始引号
    std::string out;
    bool closed = false;
    while (!eof()) {
        unsigned char c = peek();
        if (c == '"' || startsWith("\xE2\x80\x9D")) {
            // 支持半角与全角右引号
            if (c == '"') advanceByte();
            else { advanceByte(); advanceByte(); advanceByte(); }
            closed = true;
            break;
        }
        if (c == '\n') {
            diag_.error("李E1003", loc, "字符串字面量未闭合");
            break;
        }
        if (c == '\\') {
            SourceLoc escLoc = curLoc();
            advanceByte();
            if (eof()) break;
            unsigned char e = peek();
            advanceByte();
            switch (e) {
                case 'n': out.push_back('\n'); break;
                case 't': out.push_back('\t'); break;
                case 'r': out.push_back('\r'); break;
                case '0': out.push_back('\0'); break;
                case '\\': out.push_back('\\'); break;
                case '"': out.push_back('"'); break;
                case '\'': out.push_back('\''); break;
                case '{': out.push_back('\x01'); break; // 哨兵：转义后的字面花括号，避免被当作插值
                case '}': out.push_back('\x02'); break;
                case 'x': {
                    int hi = 0, lo = 0;
                    auto hexv = [](unsigned char ch) -> int {
                        if (ch >= '0' && ch <= '9') return ch - '0';
                        if (ch >= 'a' && ch <= 'f') return ch - 'a' + 10;
                        if (ch >= 'A' && ch <= 'F') return ch - 'A' + 10;
                        return -1;
                    };
                    hi = hexv(peek());
                    if (hi >= 0) { advanceByte(); lo = hexv(peek()); if (lo >= 0) advanceByte(); else lo = 0; }
                    else hi = 0;
                    out.push_back((char)((hi << 4) | lo));
                    break;
                }
                case 'u': {
                    // \u{XXXX} 形式的 Unicode 转义
                    if (peek() == '{') {
                        advanceByte();
                        uint32_t cp = 0;
                        while (!eof() && peek() != '}') {
                            unsigned char ch = peek();
                            int d = -1;
                            if (ch >= '0' && ch <= '9') d = ch - '0';
                            else if (ch >= 'a' && ch <= 'f') d = ch - 'a' + 10;
                            else if (ch >= 'A' && ch <= 'F') d = ch - 'A' + 10;
                            if (d < 0) break;
                            cp = cp * 16 + (uint32_t)d;
                            advanceByte();
                        }
                        if (peek() == '}') advanceByte();
                        out += utf8Encode(cp);
                    } else {
                        out.push_back('u');
                    }
                    break;
                }
                default:
                    diag_.error("李E1004", escLoc, std::string("未知的转义序列 '\\") + (char)e + "'");
                    out.push_back((char)e);
                    break;
            }
            continue;
        }
        out.push_back((char)c);
        advanceByte();
    }
    if (!closed) diag_.error("李E1003", loc, "字符串字面量未闭合");
    Token t;
    t.kind = TK::String;
    t.loc = loc;
    t.text = src_.substr(start, pos_ - start);
    t.strVal = out;
    return t;
}

Token Lexer::lexChar() {
    SourceLoc loc = curLoc();
    size_t start = pos_;
    advanceByte(); // 跳过 '
    if (eof()) {
        diag_.error("李E1006", loc, "字符字面量未闭合");
        Token t; t.kind = TK::Char; t.loc = loc; t.text = "''"; return t;
    }
    uint32_t cp = 0;
    if (peek() == '\\') {
        advanceByte();
        unsigned char e = peek();
        advanceByte();
        switch (e) {
            case 'n': cp = '\n'; break;
            case 't': cp = '\t'; break;
            case 'r': cp = '\r'; break;
            case '0': cp = 0; break;
            case '\\': cp = '\\'; break;
            case '\'': cp = '\''; break;
            case '"': cp = '"'; break;
            default: cp = e; break;
        }
    } else {
        size_t len = 1;
        cp = peekCodepoint(src_, pos_, len);
        for (size_t i = 0; i < len; ++i) advanceByte();
    }
    if (peek() == '\'') advanceByte();
    else diag_.error("李E1006", loc, "字符字面量未闭合");
    Token t;
    t.kind = TK::Char;
    t.loc = loc;
    t.text = src_.substr(start, pos_ - start);
    t.charVal = cp;
    return t;
}

bool Lexer::tryPunct(Token& out) {
    SourceLoc loc = curLoc();
    size_t start = pos_;
    // 先匹配三字符运算符
    struct Pat { const char* s; TK k; };
    static const Pat three[] = {
        {"<<=", TK::ShlEq}, {">>=", TK::ShrEq}, {"..=", TK::DotDot},
    };
    for (const auto& p : three) {
        if (startsWith(p.s)) {
            size_t n = std::strlen(p.s);
            for (size_t i = 0; i < n; ++i) advanceByte();
            out = make(p.k, start, loc, "");
            return true;
        }
    }
    static const Pat two[] = {
        {"==", TK::EqEq}, {"!=", TK::NotEq}, {"<=", TK::Le}, {">=", TK::Ge},
        {"<<", TK::Shl}, {">>", TK::Shr}, {"&&", TK::AndAnd}, {"||", TK::PipePipe},
        {"+=", TK::PlusEq}, {"-=", TK::MinusEq}, {"*=", TK::StarEq},
        {"/=", TK::SlashEq}, {"%=", TK::PercentEq}, {"&=", TK::AmpEq},
        {"|=", TK::PipeEq}, {"^=", TK::CaretEq}, {"->", TK::Arrow},
        {"=>", TK::FatArrow}, {"..", TK::DotDot},
    };
    for (const auto& p : two) {
        if (startsWith(p.s)) {
            for (size_t i = 0; i < 2; ++i) advanceByte();
            out = make(p.k, start, loc, "");
            return true;
        }
    }
    // 单字符半角符号
    unsigned char c = peek();
    TK single = TK::End;
    switch (c) {
        case '(': single = TK::LParen; break;
        case ')': single = TK::RParen; break;
        case '{': single = TK::LBrace; break;
        case '}': single = TK::RBrace; break;
        case '[': single = TK::LBracket; break;
        case ']': single = TK::RBracket; break;
        case ',': single = TK::Comma; break;
        case ';': single = TK::Semi; break;
        case ':': single = TK::Colon; break;
        case '.': single = TK::Dot; break;
        case '?': single = TK::Question; break;
        case '@': single = TK::At; break;
        case '+': single = TK::Plus; break;
        case '-': single = TK::Minus; break;
        case '*': single = TK::Star; break;
        case '/': single = TK::Slash; break;
        case '%': single = TK::Percent; break;
        case '&': single = TK::Amp; break;
        case '|': single = TK::Pipe; break;
        case '^': single = TK::Caret; break;
        case '!': single = TK::Bang; break;
        case '~': single = TK::Tilde; break;
        case '<': single = TK::Lt; break;
        case '>': single = TK::Gt; break;
        case '=': single = TK::Eq; break;
        default: break;
    }
    if (single != TK::End) {
        advanceByte();
        out = make(single, start, loc, "");
        return true;
    }
    // 全角标点容错映射
    struct WidePat { const char* s; TK k; };
    static const WidePat wide[] = {
        {"（", TK::LParen}, {"）", TK::RParen}, {"｛", TK::LBrace}, {"｝", TK::RBrace},
        {"［", TK::LBracket}, {"］", TK::RBracket}, {"【", TK::LBracket}, {"】", TK::RBracket},
        {"，", TK::Comma}, {"；", TK::Semi}, {"：", TK::Colon}, {"。", TK::Dot},
        {"？", TK::Question}, {"！", TK::Bang}, {"＝", TK::Eq}, {"＜", TK::Lt}, {"＞", TK::Gt},
        {"＋", TK::Plus}, {"－", TK::Minus}, {"＊", TK::Star}, {"／", TK::Slash}, {"％", TK::Percent},
        {"＆", TK::Amp}, {"｜", TK::Pipe}, {"＾", TK::Caret}, {"～", TK::Tilde},
    };
    for (const auto& p : wide) {
        if (startsWith(p.s)) {
            for (size_t i = 0; i < 3; ++i) advanceByte();
            out = make(p.k, start, loc, "");
            return true;
        }
    }
    return false;
}

Token Lexer::next() {
    skipSpaceAndComments();
    if (eof()) {
        Token t;
        t.kind = TK::End;
        t.loc = curLoc();
        return t;
    }
    SourceLoc loc = curLoc();
    size_t len = 0;
    uint32_t cp = peekCodepoint(src_, pos_, len);
    if (cp >= 0x80) {
        // 全角引号容错进入字符串
        if (cp == 0x201C) return lexString('"');
        // 全角标点需先于标识符判定，否则会被并入前一个中文标识符
        Token wideTok;
        if (tryPunct(wideTok)) return wideTok;
    }
    if (isIdentStartCp(cp)) {
        return lexIdentOrKeyword();
    }
    if (isAsciiDigit(peek())) return lexNumber();
    if (peek() == '"') return lexString('"');
    if (peek() == '\'') return lexChar();
    Token out;
    if (tryPunct(out)) return out;
    // 无法识别的字符
    SourceLoc badLoc = loc;
    std::string bad;
    for (size_t i = 0; i < len; ++i) {
        bad.push_back((char)peek());
        advanceByte();
    }
    diag_.error("李E1001", badLoc, "无法识别的字符 '" + bad + "'");
    // 继续扫描下一个有效单元
    return next();
}

std::vector<Token> Lexer::scanAll() {
    std::vector<Token> toks;
    for (;;) {
        Token t = next();
        toks.push_back(t);
        if (t.kind == TK::End) break;
    }
    return toks;
}

} // namespace li
