//! `text!` and `put!` take what `format!` and `write!` take, and write each part of the template
//! straight to the string. The standard ones go through `core::fmt`, which calls through a pointer
//! for every part and grows the string as it goes; writing SVG is mostly that.

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

enum Part {
    Text(String),
    /// An argument by its place, and the format specification after its colon.
    Argument(usize, String),
}

/// `format!`, for arguments that are `Put`.
#[proc_macro]
pub fn text(input: TokenStream) -> TokenStream {
    let (parts, arguments) = read(input);
    let out: TokenStream = "text_out".parse().unwrap();
    let mut body: TokenStream = format!("let mut text_out = ::std::string::String::with_capacity({});", size(&parts)).parse().unwrap();
    body.extend(write(&out, &parts));
    body.extend(out);
    bind(arguments, body)
}

/// `_ = write!(…)`, for a string and arguments that are `Put`.
#[proc_macro]
pub fn put(input: TokenStream) -> TokenStream {
    let mut tokens = input.into_iter();
    let out: TokenStream = tokens.by_ref().take_while(|token| !is(token, ',')).collect();
    let (parts, arguments) = read(tokens.collect());
    let mut body = call(&out, "make_room", size(&parts).parse().unwrap());
    body.extend(write(&out, &parts));
    bind(arguments, body)
}

// How long the text gets.
fn size(parts: &[Part]) -> String {
    let literal: usize = parts.iter().map(|part| if let Part::Text(text) = part { text.len() } else { 0 }).sum();
    let arguments = parts.iter().filter_map(|part| if let Part::Argument(place, _) = part { Some(place) } else { None });
    arguments.fold(literal.to_string(), |sum, place| format!("{sum} + crate::util::put::Put::size(text_{place})"))
}

// Evaluates each argument once and in order, and keeps what it borrows from until the text is written.
fn bind(arguments: Vec<TokenStream>, body: TokenStream) -> TokenStream {
    let group = |delimiter, stream| TokenTree::Group(Group::new(delimiter, stream));
    let mut values = TokenStream::new();
    let mut names = TokenStream::new();
    for (k, argument) in arguments.into_iter().enumerate() {
        values.extend([TokenTree::Punct(Punct::new('&', Spacing::Alone)), group(Delimiter::Parenthesis, argument)]);
        names.extend([TokenTree::Ident(Ident::new(&format!("text_{k}"), Span::call_site()))]);
        for list in [&mut values, &mut names] {
            list.extend([TokenTree::Punct(Punct::new(',', Spacing::Alone))]);
        }
    }
    let mut out: TokenStream = "match".parse().unwrap();
    out.extend([group(Delimiter::Parenthesis, values)]);
    let mut arm = TokenStream::from(group(Delimiter::Parenthesis, names));
    arm.extend("=>".parse::<TokenStream>().unwrap());
    arm.extend([group(Delimiter::Brace, body)]);
    out.extend([group(Delimiter::Brace, arm)]);
    group(Delimiter::Brace, out).into()
}

fn is(token: &TokenTree, c: char) -> bool {
    matches!(token, TokenTree::Punct(punct) if punct.as_char() == c)
}

// The template's parts and the expressions they refer to.
fn read(input: TokenStream) -> (Vec<Part>, Vec<TokenStream>) {
    let mut groups: Vec<Vec<TokenTree>> = vec![Vec::new()];
    for token in input {
        if is(&token, ',') {
            groups.push(Vec::new());
        } else {
            groups.last_mut().unwrap().push(token);
        }
    }
    if groups.last().unwrap().is_empty() {
        groups.pop();
    }
    let mut groups = groups.into_iter();
    let mut template = groups.next().expect("a template").into_iter().next().expect("a template");
    // A literal from a macro_rules expansion comes in a group.
    while let TokenTree::Group(group) = &template {
        template = group.stream().into_iter().next().expect("a template");
    }
    let span = template.span();
    let template = unquote(&template.to_string());

    let mut names: Vec<Option<String>> = Vec::new();
    let mut arguments: Vec<TokenStream> = Vec::new();
    for group in groups {
        let named = matches!(&group[..], [TokenTree::Ident(_), equals, next, ..] if is(equals, '=') && !is(next, '='));
        names.push(named.then(|| group[0].to_string()));
        arguments.push(group.into_iter().skip(if named { 2 } else { 0 }).collect());
    }

    let mut parts = Vec::new();
    let mut text = String::new();
    let mut next = 0;
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if (c == '{' || c == '}') && chars.peek() == Some(&c) {
            chars.next();
            text.push(c);
        } else if c == '{' {
            let inside: String = chars.by_ref().take_while(|&c| c != '}').collect();
            let (name, specification) = inside.split_once(':').unwrap_or((&inside, ""));
            let place = if name.is_empty() {
                next += 1;
                next - 1
            } else if let Ok(place) = name.parse() {
                place
            } else {
                names.iter().position(|known| known.as_deref() == Some(name)).unwrap_or_else(|| {
                    names.push(Some(name.into()));
                    arguments.push(TokenTree::Ident(Ident::new(name, span)).into());
                    names.len() - 1
                })
            };
            if !text.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut text)));
            }
            parts.push(Part::Argument(place, specification.into()));
        } else {
            text.push(c);
        }
    }
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    let unused = (0..arguments.len()).find(|&k| !parts.iter().any(|part| matches!(part, Part::Argument(place, _) if *place == k)));
    assert!(unused.is_none(), "argument never used: {}", arguments[unused.unwrap_or(0)]);
    (parts, arguments)
}

// The value of a string literal.
fn unquote(literal: &str) -> String {
    if let Some(raw) = literal.strip_prefix('r') {
        let raw = raw.trim_matches('#');
        return raw[1..raw.len() - 1].into();
    }
    let mut out = String::new();
    let mut chars = literal[1..literal.len() - 1].chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next().expect("an escape") {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
            'u' => {
                let code: String = chars.by_ref().take_while(|&c| c != '}').filter(|&c| c != '{').collect();
                out.push(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32).expect("a character"));
            }
            c @ ('\\' | '\'' | '"') => out.push(c),
            c => panic!("escape \\{c} is not supported"),
        }
    }
    out
}

fn call(out: &TokenStream, method: &str, argument: TokenStream) -> TokenStream {
    let mut tokens = out.clone();
    tokens.extend([
        TokenTree::Punct(Punct::new('.', Spacing::Alone)),
        TokenTree::Ident(Ident::new(method, Span::call_site())),
        TokenTree::Group(Group::new(Delimiter::Parenthesis, argument)),
        TokenTree::Punct(Punct::new(';', Spacing::Alone)),
    ]);
    tokens
}

fn write(out: &TokenStream, parts: &[Part]) -> TokenStream {
    let mut body: TokenStream = "#[allow(unused_imports)] use crate::util::put::PutInto as _;".parse().unwrap();
    for part in parts {
        body.extend(match part {
            Part::Text(text) if text.chars().count() == 1 => {
                call(out, "push", TokenTree::Literal(Literal::character(text.chars().next().unwrap())).into())
            }
            Part::Text(text) => call(out, "push_str", TokenTree::Literal(Literal::string(text)).into()),
            Part::Argument(place, specification) if specification.is_empty() => {
                call(out, "put", TokenTree::Ident(Ident::new(&format!("text_{place}"), Span::call_site())).into())
            }
            Part::Argument(place, specification) => {
                call(out, "put_formatted", format!("::std::format_args!(\"{{:{specification}}}\", text_{place})").parse().unwrap())
            }
        });
    }
    body
}
