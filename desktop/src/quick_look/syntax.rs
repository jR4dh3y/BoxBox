//! Colours for text in Quick Look and the Details panel: comments, strings,
//! numbers, keywords, types and calls for code; keys for configuration;
//! headings, emphasis, code and links for Markdown; tags for HTML and XML;
//! added and removed lines for a diff. A small lexer per family of languages
//! colours the whole file in one pass as it loads, carrying open comments and
//! strings from line to line. Editors' grammars would colour more exactly,
//! but would be most of the app's size. The colours are VS Code's Dark+,
//! which the web app's Monaco editor uses.

use std::ops::Range;

use gpui::{rgb, FontStyle, FontWeight, HighlightStyle, Hsla, SharedString, UnderlineStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    Comment,
    String,
    Number,
    Keyword,
    /// `true`, `null` and their like.
    Literal,
    Type,
    Function,
    /// A key in JSON, YAML, TOML or INI, a shell variable, an HTML attribute.
    Key,
    Tag,
    Punctuation,
    Heading,
    Strong,
    Emphasis,
    Code,
    Link,
    Quote,
    Inserted,
    Deleted,
}

/// Part of a line, in bytes, and how it is coloured.
pub(crate) type Span = (Range<usize>, Token);

pub(crate) fn style(token: Token) -> HighlightStyle {
    let color = |hex: u32| HighlightStyle { color: Some(Hsla::from(rgb(hex))), ..HighlightStyle::default() };
    match token {
        Token::Comment => color(0x6a9955),
        Token::String | Token::Code => color(0xce9178),
        Token::Number => color(0xb5cea8),
        Token::Keyword | Token::Literal | Token::Tag => color(0x569cd6),
        Token::Type => color(0x4ec9b0),
        Token::Function => color(0xdcdcaa),
        Token::Key => color(0x9cdcfe),
        Token::Punctuation => color(0x808080),
        Token::Heading => HighlightStyle { font_weight: Some(FontWeight::BOLD), ..color(0x569cd6) },
        Token::Strong => HighlightStyle { font_weight: Some(FontWeight::BOLD), ..HighlightStyle::default() },
        Token::Emphasis => HighlightStyle { font_style: Some(FontStyle::Italic), ..HighlightStyle::default() },
        Token::Link => HighlightStyle { underline: Some(UnderlineStyle { thickness: gpui::px(1.), color: None, wavy: false }), ..color(0x4a9eff) },
        Token::Quote => HighlightStyle { font_style: Some(FontStyle::Italic), ..color(0x6a9955) },
        Token::Inserted => color(0x81b88b),
        Token::Deleted => color(0xf14c4c),
    }
}

/// How a language's code is lexed.
pub(crate) struct Grammar {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// String delimiters, longest first.
    quotes: &'static [&'static str],
    /// The delimiters whose strings may go on past the end of a line.
    multiline: &'static [&'static str],
    keywords: &'static [&'static str],
    literals: &'static [&'static str],
    types: &'static [&'static str],
    /// A capitalised word is a type, as in Rust, Java and TypeScript.
    capital_types: bool,
    /// `'` quotes a character only when it closes soon; else it is Rust's lifetime.
    char_quotes: bool,
    case_insensitive: bool,
    /// `$name` and `${…}` are variables.
    dollar_variables: bool,
    /// A line starting with `#word` is a preprocessor line.
    preprocessor: bool,
    /// A string followed by `:` is a key, as in JSON.
    string_keys: bool,
    keys: Keys,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Keys {
    None,
    /// `key:` starts a line, as in YAML.
    Colon,
    /// `key =` starts a line and `[section]` heads a part, as in TOML and INI.
    Equals,
}

const NONE: &[&str] = &[];

const fn grammar() -> Grammar {
    Grammar {
        line_comments: NONE,
        block_comment: None,
        quotes: &["\"", "'"],
        multiline: NONE,
        keywords: NONE,
        literals: &["true", "false", "null"],
        types: NONE,
        capital_types: false,
        char_quotes: false,
        case_insensitive: false,
        dollar_variables: false,
        preprocessor: false,
        string_keys: false,
        keys: Keys::None,
    }
}

static RUST: Grammar = Grammar {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    multiline: &["\""],
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
        "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "type", "unsafe", "use", "where", "while", "macro_rules",
    ],
    literals: &["true", "false", "None", "Some", "Ok", "Err", "Self"],
    types: &["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64", "bool", "char", "str"],
    capital_types: true,
    char_quotes: true,
    ..grammar()
};

static C_FAMILY: Grammar = Grammar {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    keywords: &[
        "abstract", "as", "async", "await", "break", "case", "catch", "class", "const", "constexpr", "continue", "default", "defer", "delete", "do", "else", "enum",
        "explicit", "extends", "extension", "extern", "final", "finally", "for", "friend", "fun", "func", "goto", "guard", "if", "implements", "import", "in", "inline",
        "interface", "internal", "is", "let", "namespace", "new", "noexcept", "object", "operator", "override", "package", "private", "protected", "protocol", "public",
        "record", "return", "sealed", "sizeof", "static", "struct", "super", "switch", "synchronized", "template", "this", "throw", "throws", "try", "typedef",
        "typename", "union", "using", "val", "var", "virtual", "volatile", "when", "where", "while", "yield",
    ],
    literals: &["true", "false", "null", "NULL", "nullptr", "nil", "self"],
    types: &["void", "int", "char", "short", "long", "float", "double", "bool", "boolean", "byte", "unsigned", "signed", "auto", "string", "size_t"],
    capital_types: true,
    preprocessor: true,
    ..grammar()
};

static SCRIPT: Grammar = Grammar {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &["\"", "'", "`"],
    multiline: &["`"],
    keywords: &[
        "abstract", "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "declare", "default", "delete", "do", "else", "enum",
        "export", "extends", "finally", "for", "from", "function", "get", "if", "implements", "import", "in", "instanceof", "interface", "keyof", "let", "namespace",
        "new", "of", "private", "protected", "public", "readonly", "return", "satisfies", "set", "static", "super", "switch", "this", "throw", "try", "type", "typeof",
        "var", "void", "while", "with", "yield",
    ],
    literals: &["true", "false", "null", "undefined", "NaN", "Infinity"],
    types: &["string", "number", "boolean", "any", "unknown", "never", "object", "symbol", "bigint"],
    capital_types: true,
    ..grammar()
};

static GO: Grammar = Grammar {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &["\"", "'", "`"],
    multiline: &["`"],
    keywords: &[
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map",
        "package", "range", "return", "select", "struct", "switch", "type", "var",
    ],
    literals: &["true", "false", "nil", "iota"],
    types: &[
        "any", "bool", "byte", "complex64", "complex128", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64", "rune", "string", "uint", "uint8",
        "uint16", "uint32", "uint64", "uintptr",
    ],
    ..grammar()
};

static PYTHON: Grammar = Grammar {
    line_comments: &["#"],
    quotes: &["\"\"\"", "'''", "\"", "'"],
    multiline: &["\"\"\"", "'''"],
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if",
        "import", "in", "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
    ],
    literals: &["True", "False", "None", "self", "cls"],
    types: &["int", "float", "str", "bool", "bytes", "list", "dict", "set", "tuple", "object"],
    capital_types: true,
    ..grammar()
};

static RUBY: Grammar = Grammar {
    line_comments: &["#"],
    keywords: &[
        "alias", "and", "begin", "break", "case", "class", "def", "do", "else", "elsif", "end", "ensure", "for", "if", "in", "module", "next", "not", "or", "redo",
        "require", "rescue", "retry", "return", "super", "then", "undef", "unless", "until", "when", "while", "yield",
    ],
    literals: &["true", "false", "nil", "self"],
    capital_types: true,
    ..grammar()
};

static SHELL: Grammar = Grammar {
    line_comments: &["#"],
    multiline: &["\"", "'"],
    keywords: &[
        "alias", "break", "case", "continue", "declare", "do", "done", "elif", "else", "esac", "eval", "exec", "exit", "export", "fi", "for", "function", "if", "in",
        "local", "readonly", "return", "select", "set", "shift", "source", "then", "trap", "unset", "until", "while",
    ],
    literals: &["true", "false"],
    dollar_variables: true,
    ..grammar()
};

static POWERSHELL: Grammar = Grammar {
    line_comments: &["#"],
    block_comment: Some(("<#", "#>")),
    multiline: &["\"", "'"],
    keywords: &[
        "begin", "break", "catch", "class", "continue", "do", "else", "elseif", "end", "exit", "filter", "finally", "for", "foreach", "function", "if", "in", "param",
        "process", "return", "switch", "throw", "trap", "try", "until", "while",
    ],
    literals: &["$true", "$false", "$null"],
    case_insensitive: true,
    dollar_variables: true,
    ..grammar()
};

static DOCKERFILE: Grammar = Grammar {
    line_comments: &["#"],
    keywords: &["add", "arg", "as", "cmd", "copy", "entrypoint", "env", "expose", "from", "healthcheck", "label", "onbuild", "run", "shell", "stopsignal", "user", "volume", "workdir"],
    case_insensitive: true,
    dollar_variables: true,
    ..grammar()
};

static MAKE: Grammar = Grammar { line_comments: &["#"], quotes: NONE, keywords: &["ifeq", "ifneq", "ifdef", "ifndef", "else", "endif", "include", "define", "endef", "export"], dollar_variables: true, ..grammar() };

static NIX: Grammar = Grammar {
    line_comments: &["#"],
    block_comment: Some(("/*", "*/")),
    quotes: &["''", "\""],
    multiline: &["''", "\""],
    keywords: &["assert", "else", "if", "import", "in", "inherit", "let", "or", "rec", "then", "with"],
    dollar_variables: true,
    ..grammar()
};

static LUA: Grammar = Grammar {
    line_comments: &["--"],
    block_comment: Some(("--[[", "]]")),
    keywords: &["and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local", "not", "or", "repeat", "return", "then", "until", "while"],
    literals: &["true", "false", "nil", "self"],
    ..grammar()
};

static SQL: Grammar = Grammar {
    line_comments: &["--"],
    block_comment: Some(("/*", "*/")),
    keywords: &[
        "add", "all", "alter", "and", "as", "asc", "begin", "between", "by", "case", "check", "commit", "constraint", "create", "cross", "database", "default", "delete",
        "desc", "distinct", "drop", "else", "end", "exists", "foreign", "from", "full", "group", "having", "if", "in", "index", "inner", "insert", "into", "is", "join",
        "key", "left", "like", "limit", "not", "offset", "on", "or", "order", "outer", "primary", "references", "returning", "right", "rollback", "select", "set",
        "table", "then", "transaction", "union", "unique", "update", "using", "values", "view", "when", "where", "with",
    ],
    literals: &["true", "false", "null"],
    types: &["int", "integer", "bigint", "smallint", "text", "varchar", "char", "boolean", "real", "float", "double", "numeric", "decimal", "date", "timestamp", "blob", "json", "jsonb", "uuid", "serial"],
    case_insensitive: true,
    ..grammar()
};

static CSS: Grammar = Grammar { block_comment: Some(("/*", "*/")), literals: &["!important"], ..grammar() };

static JSON: Grammar = Grammar { line_comments: &["//"], block_comment: Some(("/*", "*/")), quotes: &["\""], string_keys: true, ..grammar() };

static YAML: Grammar = Grammar {
    line_comments: &["#"],
    literals: &["true", "false", "null", "yes", "no", "on", "off", "True", "False", "Yes", "No", "~"],
    keys: Keys::Colon,
    ..grammar()
};

static TOML: Grammar = Grammar {
    line_comments: &["#", ";"],
    quotes: &["\"\"\"", "'''", "\"", "'"],
    multiline: &["\"\"\"", "'''"],
    literals: &["true", "false"],
    keys: Keys::Equals,
    ..grammar()
};

static ELIXIR: Grammar = Grammar {
    line_comments: &["#"],
    quotes: &["\"\"\"", "\"", "'"],
    multiline: &["\"\"\""],
    keywords: &["after", "case", "catch", "cond", "def", "defmodule", "defp", "do", "else", "end", "fn", "for", "if", "import", "in", "quote", "receive", "rescue", "try", "unless", "use", "when", "with"],
    literals: &["true", "false", "nil"],
    capital_types: true,
    ..grammar()
};

static HASKELL: Grammar = Grammar {
    line_comments: &["--"],
    block_comment: Some(("{-", "-}")),
    keywords: &["case", "class", "data", "deriving", "do", "else", "if", "import", "in", "instance", "let", "module", "newtype", "of", "then", "type", "where"],
    literals: &["True", "False", "Nothing", "Just"],
    capital_types: true,
    char_quotes: true,
    ..grammar()
};

/// How a file's text is coloured.
#[derive(Clone, Copy)]
pub(crate) enum Language {
    Plain,
    Code(&'static Grammar),
    Markdown,
    Markup,
    Diff,
}

impl Language {
    /// By the file's name, as the web app's `getMonacoLanguage` picks.
    pub(crate) fn of(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let code = |grammar: &'static Grammar| Language::Code(grammar);
        match lower.as_str() {
            "dockerfile" | "containerfile" => return code(&DOCKERFILE),
            "makefile" | "gnumakefile" | "justfile" => return code(&MAKE),
            "cmakelists.txt" | "pkgbuild" | "apkbuild" | ".bashrc" | ".bash_profile" | ".zshrc" | ".zprofile" | ".profile" | ".envrc" => return code(&SHELL),
            ".gitconfig" | ".editorconfig" => return code(&TOML),
            _ => {}
        }
        let extension = lower.rsplit_once('.').map_or("", |(_, extension)| extension);
        match extension {
            "rs" => code(&RUST),
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hxx" | "hh" | "m" | "mm" | "java" | "kt" | "kts" | "cs" | "swift" | "dart" | "scala" | "groovy" | "gradle" | "zig"
            | "v" | "proto" | "glsl" | "hlsl" | "wgsl" | "frag" | "vert" => code(&C_FAMILY),
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => code(&SCRIPT),
            "go" => code(&GO),
            "py" | "pyi" | "pyw" => code(&PYTHON),
            "rb" | "rake" | "gemspec" => code(&RUBY),
            "sh" | "bash" | "zsh" | "fish" | "ksh" | "env" => code(&SHELL),
            "ps1" | "psm1" | "psd1" => code(&POWERSHELL),
            "mk" | "mak" => code(&MAKE),
            "nix" => code(&NIX),
            "lua" => code(&LUA),
            "sql" => code(&SQL),
            "css" | "scss" | "sass" | "less" => code(&CSS),
            "json" | "jsonc" | "json5" | "geojson" | "lock" | "webmanifest" | "ipynb" => code(&JSON),
            "yaml" | "yml" => code(&YAML),
            "toml" | "ini" | "cfg" | "conf" | "desktop" | "service" | "properties" => code(&TOML),
            "ex" | "exs" => code(&ELIXIR),
            "hs" => code(&HASKELL),
            "md" | "markdown" | "mdx" => Language::Markdown,
            "html" | "htm" | "xhtml" | "xml" | "svg" | "plist" | "vue" | "svelte" | "astro" | "xaml" | "csproj" | "fcproj" => Language::Markup,
            "diff" | "patch" => Language::Diff,
            _ => Language::Plain,
        }
    }

    /// A Markdown code block's language, from the word after its fence.
    fn of_fence(info: &str) -> Option<&'static Grammar> {
        let word = info.split(|c: char| c.is_whitespace() || c == '{' || c == ',').next().unwrap_or("").to_ascii_lowercase();
        let name = match word.as_str() {
            "" => return None,
            "rust" => "x.rs",
            "javascript" | "typescript" => "x.js",
            "python" => "x.py",
            "golang" => "x.go",
            "shell" | "console" | "shellscript" => "x.sh",
            "powershell" | "pwsh" => "x.ps1",
            "ruby" => "x.rb",
            "c++" | "csharp" | "c#" | "kotlin" | "objc" => "x.c",
            "dockerfile" => "Dockerfile",
            "make" | "makefile" => "Makefile",
            "elixir" => "x.ex",
            "haskell" => "x.hs",
            other => return Self::of_extension(other),
        };
        match Self::of(name) {
            Language::Code(grammar) => Some(grammar),
            _ => None,
        }
    }

    fn of_extension(extension: &str) -> Option<&'static Grammar> {
        match Self::of(&format!("x.{extension}")) {
            Language::Code(grammar) => Some(grammar),
            _ => None,
        }
    }
}

/// What is still open at the end of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    Nothing,
    Comment,
    String(&'static str),
    /// Inside an HTML or XML tag's attributes.
    Tag,
}

#[derive(Clone, Copy)]
struct Fence {
    marker: u8,
    length: usize,
    grammar: Option<&'static Grammar>,
    open: Open,
}

/// The colours of every line of a file, in the language its name says.
pub(crate) fn highlight(language: Language, lines: &[SharedString]) -> Vec<Vec<Span>> {
    let mut open = Open::Nothing;
    let mut fence: Option<Fence> = None;
    lines
        .iter()
        .map(|line| {
            let mut spans = Vec::new();
            match language {
                Language::Plain => {}
                Language::Code(grammar) => open = code(grammar, line, open, &mut spans),
                Language::Markup => open = markup(line, open, &mut spans),
                Language::Markdown => fence = markdown(line, fence, &mut spans),
                Language::Diff => diff(line, &mut spans),
            }
            spans
        })
        .collect()
}

fn push(spans: &mut Vec<Span>, range: Range<usize>, token: Token) {
    if range.is_empty() {
        return;
    }
    // Neighbours of one colour are one run.
    if let Some((last, last_token)) = spans.last_mut() {
        if *last_token == token && last.end == range.start {
            last.end = range.end;
            return;
        }
    }
    spans.push((range, token));
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The end of a string opened before `from` by `quote`, past its closing quote.
/// Bytes are compared, since an escape may skip into a character.
fn string_end(line: &str, from: usize, quote: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut at = from;
    while at < bytes.len() {
        if bytes[at] == b'\\' && quote != "''" {
            at += 2;
            continue;
        }
        if bytes[at..].starts_with(quote.as_bytes()) {
            return Some(at + quote.len());
        }
        at += 1;
    }
    None
}

/// A character literal at `at`, such as `'a'` or `'\u{1F600}'`, and not a lifetime.
fn char_end(line: &str, at: usize) -> Option<usize> {
    let rest = &line[at + 1..];
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if first == '\\' {
        return rest.get(2..)?.find('\'').filter(|close| *close <= 10).map(|close| at + 1 + 2 + close + 1);
    }
    let (close, quote) = chars.next()?;
    (quote == '\'').then_some(at + 1 + close + 1)
}

fn leading(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// A key at the start of a line, and where lexing goes on after it.
fn key(grammar: &Grammar, line: &str, spans: &mut Vec<Span>) -> usize {
    let start = leading(line);
    let rest = &line[start..];
    match grammar.keys {
        Keys::None => start,
        Keys::Equals => {
            if rest.starts_with('[') {
                if let Some(close) = rest.find(']') {
                    push(spans, start..start + close + 1, Token::Type);
                    return start + close + 1;
                }
            }
            match rest.find('=') {
                Some(equals) if !rest[..equals].contains(['"', '\'', '#', ';']) && equals > 0 => {
                    push(spans, start..start + rest[..equals].trim_end().len(), Token::Key);
                    start + equals + 1
                }
                _ => start,
            }
        }
        Keys::Colon => {
            let item = if rest.starts_with("- ") { 2 } else { 0 };
            let body = &rest[item..];
            if item > 0 {
                push(spans, start..start + 1, Token::Punctuation);
            }
            let colon = body.find(": ").or_else(|| body.strip_suffix(':').map(|key| key.len()));
            match colon {
                Some(colon) if colon > 0 && !body[..colon].contains(['"', '\'', '#', '{', '[']) => {
                    let from = start + item;
                    push(spans, from..from + colon, Token::Key);
                    from + colon + 1
                }
                _ => start + item,
            }
        }
    }
}

fn code(grammar: &Grammar, line: &str, open: Open, spans: &mut Vec<Span>) -> Open {
    let bytes = line.as_bytes();
    let mut at = match open {
        Open::Comment => {
            let Some((_, close)) = grammar.block_comment else { return Open::Nothing };
            let Some(found) = line.find(close) else {
                push(spans, 0..line.len(), Token::Comment);
                return Open::Comment;
            };
            push(spans, 0..found + close.len(), Token::Comment);
            found + close.len()
        }
        Open::String(quote) => {
            let Some(end) = string_end(line, 0, quote) else {
                push(spans, 0..line.len(), Token::String);
                return open;
            };
            push(spans, 0..end, Token::String);
            end
        }
        Open::Nothing | Open::Tag => {
            let at = key(grammar, line, spans);
            if grammar.preprocessor && line[at..].starts_with('#') {
                let word = line[at + 1..].bytes().take_while(|byte| is_word(*byte)).count();
                push(spans, at..at + 1 + word, Token::Keyword);
                at + 1 + word
            } else {
                at
            }
        }
    };
    while at < bytes.len() {
        let rest = &line[at..];
        let byte = bytes[at];
        if let Some((start, close)) = grammar.block_comment.filter(|(start, _)| rest.starts_with(start)) {
            match rest[start.len()..].find(close) {
                Some(found) => {
                    let end = at + start.len() + found + close.len();
                    push(spans, at..end, Token::Comment);
                    at = end;
                    continue;
                }
                None => {
                    push(spans, at..line.len(), Token::Comment);
                    return Open::Comment;
                }
            }
        }
        // A `#` inside a word, as in `$#` or a URL's fragment, starts no comment.
        let comment = grammar.line_comments.iter().any(|mark| rest.starts_with(mark) && (*mark != "#" || at == 0 || bytes[at - 1].is_ascii_whitespace()));
        if comment {
            push(spans, at..line.len(), Token::Comment);
            return Open::Nothing;
        }
        if let Some(quote) = grammar.quotes.iter().find(|quote| rest.starts_with(**quote)) {
            if *quote == "'" && grammar.char_quotes {
                match char_end(line, at) {
                    Some(end) => {
                        push(spans, at..end, Token::String);
                        at = end;
                    }
                    None => at += 1,
                }
                continue;
            }
            match string_end(line, at + quote.len(), quote) {
                Some(end) => {
                    let keyed = grammar.string_keys && line[end..].trim_start().starts_with(':');
                    push(spans, at..end, if keyed { Token::Key } else { Token::String });
                    at = end;
                }
                None => {
                    push(spans, at..line.len(), Token::String);
                    return if grammar.multiline.contains(quote) { Open::String(quote) } else { Open::Nothing };
                }
            }
            continue;
        }
        let after_word = at > 0 && is_word(bytes[at - 1]);
        if byte.is_ascii_digit() && !after_word {
            let length = rest.bytes().take_while(|byte| is_word(*byte) || *byte == b'.').count();
            push(spans, at..at + length, Token::Number);
            at += length;
            continue;
        }
        if grammar.dollar_variables && byte == b'$' {
            let length = match bytes.get(at + 1) {
                Some(b'{') => rest.find('}').map_or(1, |close| close + 1),
                Some(next) if is_word(*next) => 1 + rest[1..].bytes().take_while(|byte| is_word(*byte)).count(),
                Some(b'@' | b'*' | b'#' | b'?' | b'!' | b'$') => 2,
                _ => 1,
            };
            let word = &line[at..at + length];
            let token = if grammar.literals.iter().any(|literal| literal.eq_ignore_ascii_case(word)) { Token::Literal } else { Token::Key };
            push(spans, at..at + length, token);
            at += length;
            continue;
        }
        if (byte.is_ascii_alphabetic() || byte == b'_' || byte == b'!') && !after_word {
            let length = if byte == b'!' { 1 + rest[1..].bytes().take_while(|byte| is_word(*byte)).count() } else { rest.bytes().take_while(|byte| is_word(*byte)).count() };
            let word = &line[at..at + length];
            let matches = |list: &[&str]| if grammar.case_insensitive { list.iter().any(|known| known.eq_ignore_ascii_case(word)) } else { list.contains(&word) };
            let token = if byte == b'!' {
                matches(grammar.literals).then_some(Token::Literal)
            } else if matches(grammar.keywords) {
                Some(Token::Keyword)
            } else if matches(grammar.literals) {
                Some(Token::Literal)
            } else if matches(grammar.types) || (grammar.capital_types && byte.is_ascii_uppercase() && word.bytes().any(|byte| byte.is_ascii_lowercase())) {
                Some(Token::Type)
            } else if line[at + length..].starts_with('(') || line[at + length..].starts_with("!(") {
                Some(Token::Function)
            } else {
                None
            };
            if let Some(token) = token {
                push(spans, at..at + length, token);
            }
            at += length.max(1);
            continue;
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
    Open::Nothing
}

fn markup(line: &str, open: Open, spans: &mut Vec<Span>) -> Open {
    let bytes = line.as_bytes();
    let mut at = 0;
    let mut open = open;
    loop {
        match open {
            Open::Comment => match line[at..].find("-->") {
                Some(found) => {
                    push(spans, at..at + found + 3, Token::Comment);
                    at += found + 3;
                    open = Open::Nothing;
                }
                None => {
                    push(spans, at..line.len(), Token::Comment);
                    return Open::Comment;
                }
            },
            Open::String(quote) => match line[at..].find(quote) {
                Some(found) => {
                    push(spans, at..at + found + 1, Token::String);
                    at += found + 1;
                    open = Open::Tag;
                }
                None => {
                    push(spans, at..line.len(), Token::String);
                    return open;
                }
            },
            Open::Tag => {
                // Attributes until the tag closes.
                while at < bytes.len() {
                    match bytes[at] {
                        b'>' => {
                            push(spans, at..at + 1, Token::Punctuation);
                            at += 1;
                            open = Open::Nothing;
                            break;
                        }
                        b'/' if bytes.get(at + 1) == Some(&b'>') => {
                            push(spans, at..at + 2, Token::Punctuation);
                            at += 2;
                            open = Open::Nothing;
                            break;
                        }
                        quote @ (b'"' | b'\'') => {
                            let quote = if quote == b'"' { "\"" } else { "'" };
                            match line[at + 1..].find(quote) {
                                Some(found) => {
                                    push(spans, at..at + found + 2, Token::String);
                                    at += found + 2;
                                }
                                None => {
                                    push(spans, at..line.len(), Token::String);
                                    return Open::String(quote);
                                }
                            }
                        }
                        byte if is_word(byte) || byte == b'-' || byte == b':' || byte == b'@' => {
                            let length = line[at..].bytes().take_while(|byte| is_word(*byte) || matches!(byte, b'-' | b':' | b'.' | b'@')).count();
                            push(spans, at..at + length, Token::Key);
                            at += length;
                        }
                        _ => at += line[at..].chars().next().map_or(1, char::len_utf8),
                    }
                }
                if open == Open::Tag {
                    return Open::Tag;
                }
            }
            Open::Nothing => {
                let Some(found) = line[at..].find('<') else { return Open::Nothing };
                at += found;
                let rest = &line[at..];
                if rest.starts_with("<!--") {
                    open = Open::Comment;
                    continue;
                }
                let mark = if rest.starts_with("</") || rest.starts_with("<?") || rest.starts_with("<!") { 2 } else { 1 };
                let name = rest[mark..].bytes().take_while(|byte| is_word(*byte) || matches!(byte, b'-' | b':' | b'.')).count();
                if name == 0 {
                    at += 1;
                    continue;
                }
                push(spans, at..at + mark, Token::Punctuation);
                push(spans, at + mark..at + mark + name, Token::Tag);
                at += mark + name;
                open = Open::Tag;
            }
        }
    }
}

fn markdown(line: &str, fence: Option<Fence>, spans: &mut Vec<Span>) -> Option<Fence> {
    let indent = leading(line);
    let rest = &line[indent..];
    let run = |marker: u8| rest.bytes().take_while(|byte| *byte == marker).count();
    if let Some(mut fence) = fence {
        if indent < 4 && run(fence.marker) >= fence.length && rest.trim_end().bytes().all(|byte| byte == fence.marker) {
            push(spans, indent..line.len(), Token::Punctuation);
            return None;
        }
        match fence.grammar {
            Some(grammar) => fence.open = code(grammar, line, fence.open, spans),
            None => push(spans, 0..line.len(), Token::Code),
        }
        return Some(fence);
    }
    if indent >= 4 {
        push(spans, 0..line.len(), Token::Code);
        return None;
    }
    for marker in *b"`~" {
        let length = run(marker);
        if length >= 3 {
            push(spans, indent..indent + length, Token::Punctuation);
            push(spans, indent + length..line.len(), Token::Keyword);
            return Some(Fence { marker, length, grammar: Language::of_fence(rest[length..].trim()), open: Open::Nothing });
        }
    }
    let hashes = run(b'#');
    if (1..=6).contains(&hashes) && rest[hashes..].chars().next().is_none_or(char::is_whitespace) {
        push(spans, indent..line.len(), Token::Heading);
        return None;
    }
    if rest.starts_with('>') {
        push(spans, indent..line.len(), Token::Quote);
        return None;
    }
    let trimmed = rest.trim_end();
    if trimmed.len() >= 3 && b"-*_".iter().any(|rule| trimmed.bytes().all(|byte| byte == *rule || byte == b' ')) {
        push(spans, indent..line.len(), Token::Punctuation);
        return None;
    }
    let mut at = indent;
    let numbered = rest.bytes().take_while(u8::is_ascii_digit).count();
    let marker = match rest.as_bytes() {
        [b'-' | b'*' | b'+', b' ', ..] => 1,
        bytes if numbered > 0 && matches!(bytes.get(numbered), Some(b'.' | b')')) && bytes.get(numbered + 1) == Some(&b' ') => numbered + 1,
        _ => 0,
    };
    if marker > 0 {
        push(spans, at..at + marker, Token::Keyword);
        at += marker + 1;
        let task = &line[at..];
        if task.starts_with("[ ]") || task.starts_with("[x]") || task.starts_with("[X]") {
            push(spans, at..at + 3, Token::Keyword);
            at += 3;
        }
    }
    inline(line, at, spans);
    None
}

/// Code, emphasis, links and table rules within a Markdown line.
fn inline(line: &str, from: usize, spans: &mut Vec<Span>) {
    let bytes = line.as_bytes();
    let mut at = from;
    let boundary = |at: usize| at == 0 || !is_word(bytes[at - 1]);
    while at < bytes.len() {
        let rest = &line[at..];
        let found = match bytes[at] {
            b'\\' => {
                at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            b'`' => {
                let ticks = rest.bytes().take_while(|byte| *byte == b'`').count();
                rest[ticks..].find(&rest[..ticks]).map(|close| (ticks + close + ticks, Token::Code))
            }
            marker @ (b'*' | b'_') if marker == b'*' || boundary(at) => {
                let double = bytes.get(at + 1) == Some(&marker);
                let mark = &rest[..if double { 2 } else { 1 }];
                let inner = &rest[mark.len()..];
                match inner.chars().next() {
                    Some(first) if !first.is_whitespace() => inner.find(mark).filter(|close| *close > 0).map(|close| (mark.len() * 2 + close, if double { Token::Strong } else { Token::Emphasis })),
                    _ => None,
                }
            }
            b'!' | b'[' => {
                let open = if bytes[at] == b'!' { 1 } else { 0 };
                match (rest.as_bytes().get(open), rest[open..].find("](")) {
                    (Some(b'['), Some(close)) => rest[open + close..].find(')').map(|end| (open + close + end + 1, Token::Link)),
                    _ => None,
                }
            }
            b'<' if rest.starts_with("<http") => rest.find('>').map(|close| (close + 1, Token::Link)),
            b'h' if boundary(at) && (rest.starts_with("https://") || rest.starts_with("http://")) => Some((rest.find(char::is_whitespace).unwrap_or(rest.len()), Token::Link)),
            b'|' => Some((1, Token::Punctuation)),
            _ => None,
        };
        match found {
            Some((length, token)) => {
                push(spans, at..at + length, token);
                at += length;
            }
            None => at += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
}

fn diff(line: &str, spans: &mut Vec<Span>) {
    let token = if line.starts_with("+++") || line.starts_with("---") {
        Token::Strong
    } else if line.starts_with('+') {
        Token::Inserted
    } else if line.starts_with('-') {
        Token::Deleted
    } else if line.starts_with("@@") {
        Token::Keyword
    } else if line.starts_with("diff ") || line.starts_with("index ") {
        Token::Comment
    } else {
        return;
    };
    push(spans, 0..line.len(), token);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colours(name: &str, text: &str) -> Vec<Vec<(String, Token)>> {
        let lines: Vec<SharedString> = text.lines().map(|line| SharedString::from(line.to_string())).collect();
        highlight(Language::of(name), &lines)
            .into_iter()
            .zip(&lines)
            .map(|(spans, line)| spans.into_iter().map(|(range, token)| (line[range].to_string(), token)).collect())
            .collect()
    }

    fn has(lines: &[Vec<(String, Token)>], text: &str, token: Token) -> bool {
        lines.iter().flatten().any(|(shown, found)| shown == text && *found == token)
    }

    #[test]
    fn code_has_its_comments_strings_numbers_keywords_and_calls_coloured() {
        let rust = colours("main.rs", "fn main() {\n    let s: &'static str = \"a \\\" b\"; // done\n    /* one\n    two */ let n = 0x1F + 'c' as u32;\n    Vec::new()\n}");
        assert!(has(&rust, "fn", Token::Keyword));
        assert!(has(&rust, "main", Token::Function));
        assert!(has(&rust, "\"a \\\" b\"", Token::String), "an escaped quote stays in the string");
        assert!(has(&rust, "// done", Token::Comment));
        assert!(!rust[1].iter().any(|(shown, _)| shown.starts_with("'static")), "a lifetime is not a character");
        assert!(has(&rust, "/* one", Token::Comment) && has(&rust, "    two */", Token::Comment), "a block comment carries to the next line");
        assert!(has(&rust, "0x1F", Token::Number) && has(&rust, "'c'", Token::String));
        assert!(has(&rust, "Vec", Token::Type) && has(&rust, "u32", Token::Type));
        let python = colours("a.py", "def f():\n    \"\"\"Doc\n    more\"\"\"\n    return None  # why");
        assert!(has(&python, "\"\"\"Doc", Token::String) && has(&python, "    more\"\"\"", Token::String));
        assert!(has(&python, "None", Token::Literal) && has(&python, "# why", Token::Comment));
        let shell = colours("run.sh", "echo \"$HOME\" ${PATH} $# # note\ncurl http://a/b#c");
        assert!(has(&shell, "${PATH}", Token::Key) && has(&shell, "$#", Token::Key) && has(&shell, "# note", Token::Comment));
        assert!(!shell[1].iter().any(|(_, token)| *token == Token::Comment), "a # in a word is not a comment");
    }

    #[test]
    fn configuration_keys_and_sections_are_coloured() {
        let json = colours("a.json", "{\"name\": \"box\", \"n\": 2, \"ok\": true}");
        assert!(has(&json, "\"name\"", Token::Key) && has(&json, "\"box\"", Token::String) && has(&json, "true", Token::Literal));
        let yaml = colours("a.yml", "jobs:\n  - name: build # ci\n    run: true");
        assert!(has(&yaml, "jobs", Token::Key) && has(&yaml, "name", Token::Key) && has(&yaml, "# ci", Token::Comment) && has(&yaml, "true", Token::Literal));
        let toml = colours("Cargo.toml", "[package]\nname = \"boxbox\"");
        assert!(has(&toml, "[package]", Token::Type) && has(&toml, "name", Token::Key));
    }

    #[test]
    fn markdown_has_headings_code_emphasis_links_and_fenced_code() {
        let markdown = colours(
            "README.md",
            "## Known boundaries\n1. **Physical** target: `forge` and _this_ [docs](https://x.y)\n```rust\nlet a = 1; // x\n```\n| a | b |\nsnake_case_word stays",
        );
        assert!(has(&markdown, "## Known boundaries", Token::Heading));
        assert!(has(&markdown, "1.", Token::Keyword) && has(&markdown, "**Physical**", Token::Strong) && has(&markdown, "`forge`", Token::Code));
        assert!(has(&markdown, "_this_", Token::Emphasis) && has(&markdown, "[docs](https://x.y)", Token::Link));
        assert!(has(&markdown, "let", Token::Keyword) && has(&markdown, "// x", Token::Comment), "a fenced block is coloured as its language");
        assert!(has(&markdown, "|", Token::Punctuation));
        assert!(markdown[6].is_empty(), "underscores inside a word are not emphasis");
    }

    #[test]
    fn markup_tags_attributes_and_comments_are_coloured() {
        let html = colours("a.html", "<div class=\"x\"\n  id='y'>text<!-- one\ntwo --></div>");
        assert!(has(&html, "div", Token::Tag) && has(&html, "class", Token::Key) && has(&html, "\"x\"", Token::String));
        assert!(has(&html, "id", Token::Key) && has(&html, "'y'", Token::String), "a tag carries to the next line");
        assert!(has(&html, "<!-- one", Token::Comment) && has(&html, "two -->", Token::Comment));
        let diff = colours("a.patch", "+added\n-removed\n@@ -1 +1 @@");
        assert!(has(&diff, "+added", Token::Inserted) && has(&diff, "-removed", Token::Deleted) && has(&diff, "@@ -1 +1 @@", Token::Keyword));
    }

    #[test]
    fn spans_stay_on_character_boundaries() {
        for name in ["a.rs", "a.md", "a.html", "a.sh", "a.yml", "a.toml"] {
            for (spans, line) in highlight(Language::of(name), &["héllo «wörld» '日本' \"ü\" $é #ö".into(), "*ä* `é` [ü](ö)".into()]).iter().zip(["héllo «wörld» '日本' \"ü\" $é #ö", "*ä* `é` [ü](ö)"]) {
                for (range, _) in spans {
                    assert!(line.is_char_boundary(range.start) && line.is_char_boundary(range.end), "{name}: {range:?} in {line}");
                }
            }
        }
    }
}
