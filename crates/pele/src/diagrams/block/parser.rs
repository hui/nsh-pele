use super::db::{edge_end, edge_pattern, edge_start, edge_thick, type_of};
use super::lexer::{T, Token, tokenize};
use super::{Edge, Stmt, StmtBlock};
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

const STATEMENT_START: &str = "'NODE_ID', 'COLUMNS', 'SPACE_BLOCK', 'BLOCK_DIAGRAM_KEY', 'id-block', 'classDef', 'class', 'style'";

struct Node {
    id: String,
    label: Option<String>,
    type_str: Option<String>,
    directions: Option<Vec<String>>,
}

// A statement with links is a list: block, edge, block, and so on.
enum Statement {
    One(StmtBlock),
    Chain(Vec<Stmt>),
}

struct Frame {
    list: Vec<Stmt>,
    header: Option<Statement>,
}

struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    i: usize,
    ids: usize,
}

impl Parser<'_> {
    fn kind(&self) -> T {
        self.tokens.get(self.i).map_or(T::End, |t| t.kind)
    }

    fn fail(&self, expected: &str) -> PeleError {
        let start = self.tokens.get(self.i).map_or(self.src.len(), |t| t.start);
        match self.kind() {
            T::Error => lexical_error(self.src, start),
            t => syntax_error(self.src, start, &text!("Expecting {expected}, got '{}'", t.name())),
        }
    }

    fn take(&mut self) -> String {
        let text = self.tokens.get(self.i).map(|t| t.text.clone()).unwrap_or_default();
        self.i += 1;
        text
    }

    fn expect(&mut self, kind: T) -> Result<String> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        Ok(self.take())
    }

    // Mermaid's ids are random. These are counted, so the same text always gives the same output.
    fn generate_id(&mut self) -> String {
        self.ids += 1;
        text!("id-{}", self.ids)
    }

    fn node(&mut self) -> Result<Node> {
        let id = self.expect(T::NodeId)?;
        if self.kind() == T::NodeDStart {
            let open = self.take();
            let label = self.expect(T::Str)?;
            let close = self.expect(T::NodeDEnd)?;
            return Ok(Node { id, label: Some(label), type_str: Some(open + &close), directions: None });
        }
        if self.kind() == T::BlockArrowStart {
            let open = self.take();
            let label = self.expect(T::Str)?;
            let mut directions = vec![self.expect(T::Dir)?];
            while self.kind() == T::Dir {
                directions.push(self.take());
            }
            let close = self.expect(T::BlockArrowEnd)?;
            return Ok(Node { id, label: Some(label), type_str: Some(open + &close), directions: Some(directions) });
        }
        Ok(Node { id, label: None, type_str: None, directions: None })
    }

    fn node_statement(&mut self) -> Result<Statement> {
        let first = self.node()?;
        let size = if self.kind() == T::Size { js::parse_int(&self.take(), 10) } else { 1.0 };
        let block = |node: Node, width: Option<f64>| StmtBlock {
            id: Some(node.id),
            label: node.label,
            kind: type_of(node.type_str.as_deref()).into(),
            directions: node.directions,
            width_in_columns: width,
            children: Vec::new(),
        };
        let mut from = Some(block(first, Some(size)));
        let mut chain: Option<Vec<Stmt>> = None;
        while matches!(self.kind(), T::Link | T::StartLink) {
            let mut label = String::new();
            let started = self.kind() == T::StartLink;
            let mut link = self.take();
            if started {
                self.expect(T::LinkLabel)?;
                label = self.expect(T::Str)?;
                link = self.expect(T::Link)?;
            }
            let to = self.node()?;
            // Mermaid keeps only the last link of `A --> B --> C` and loses its start. Here every link counts.
            let chain = chain.get_or_insert_with(|| {
                from.take().map(|b| Stmt::Block(StmtBlock { width_in_columns: None, ..b })).into_iter().collect()
            });
            let last = match chain.last() {
                Some(Stmt::Block(b)) => b.id.clone().unwrap_or_default(),
                _ => String::new(),
            };
            let end = to.id.clone();
            chain.push(Stmt::Edge(Edge {
                id: text!("{last}-{end}"),
                start: last,
                end,
                label,
                thick: edge_thick(&link),
                dotted: edge_pattern(&link),
                arrow_end: edge_end(&link),
                arrow_start: edge_start(&link),
            }));
            chain.push(Stmt::Block(block(to, None)));
        }
        Ok(match (chain, from) {
            (Some(chain), _) => Statement::Chain(chain),
            (None, from) => Statement::One(from.unwrap_or_default()),
        })
    }
}

fn push(list: &mut Vec<Stmt>, statement: Statement) {
    match statement {
        Statement::One(block) => list.push(Stmt::Block(block)),
        Statement::Chain(chain) => list.extend(chain),
    }
}

/// The statements of the diagram, and how many ids were generated for them.
pub fn parse_block(src: &str) -> Result<(Vec<Stmt>, usize)> {
    let mut r = Parser { src, tokens: tokenize(src), i: 0, ids: 0 };
    r.expect(T::Key)?;
    // Composites nest without recursion: each open one keeps the statement list of its parent.
    let mut open: Vec<Frame> = Vec::new();
    let mut list: Vec<Stmt> = Vec::new();
    loop {
        match r.kind() {
            T::NodeId => {
                let statement = r.node_statement()?;
                push(&mut list, statement);
            }
            T::Columns => list.push(Stmt::Columns(js::parse_int(&r.take(), 10))),
            T::SpaceBlock => {
                let width = js::parse_int(&r.take(), 10);
                list.push(Stmt::Space { id: r.generate_id(), width });
            }
            T::Key => {
                r.i += 1;
                open.push(Frame { list: std::mem::take(&mut list), header: None });
            }
            T::IdBlock => {
                r.i += 1;
                if r.kind() != T::NodeId {
                    return Err(r.fail("'NODE_ID'"));
                }
                let header = r.node_statement()?;
                open.push(Frame { list: std::mem::take(&mut list), header: Some(header) });
            }
            T::BlockEnd => {
                let Some(frame) = open.pop().filter(|_| !list.is_empty()) else { return Err(r.fail(STATEMENT_START)) };
                r.i += 1;
                let id = r.generate_id();
                let children = std::mem::replace(&mut list, frame.list);
                let composite = match frame.header {
                    None => StmtBlock { id: Some(id), label: Some(String::new()), ..StmtBlock::composite(children) },
                    Some(Statement::One(header)) => StmtBlock { kind: "composite".into(), children, ..header },
                    // A composite whose header was a link statement has no id of its own.
                    Some(Statement::Chain(_)) => StmtBlock::composite(children),
                };
                list.push(Stmt::Block(composite));
            }
            T::ClassDef => {
                r.i += 1;
                let id = js::trim(&r.expect(T::ClassDefId)?).to_string();
                let css = js::trim(&r.expect(T::ClassDefStyleOpts)?).to_string();
                list.push(Stmt::ClassDef { id, css });
            }
            T::Class => {
                r.i += 1;
                let ids = js::trim(&r.expect(T::ClassEntityIds)?).to_string();
                let class = js::trim(&r.expect(T::StyleClass)?).to_string();
                list.push(Stmt::ApplyClass { ids, class });
            }
            T::Style => {
                r.i += 1;
                let id = js::trim(&r.expect(T::StyleEntityIds)?).to_string();
                let styles = js::trim(&r.expect(T::StyleDefinitionData)?).to_string();
                list.push(Stmt::ApplyStyles { id, styles });
            }
            T::Eof => {
                if !open.is_empty() {
                    return Err(r.fail(&text!("{STATEMENT_START}, 'end'")));
                }
                if list.is_empty() {
                    return Err(r.fail(STATEMENT_START));
                }
                return Ok((list, r.ids));
            }
            _ => {
                let more = if list.is_empty() {
                    ""
                } else if open.is_empty() {
                    ", 'EOF'"
                } else {
                    ", 'end'"
                };
                return Err(r.fail(&text!("{STATEMENT_START}{more}")));
            }
        }
    }
}
