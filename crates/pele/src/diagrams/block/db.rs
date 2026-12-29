use super::{Block, BlockDiagram, Stmt, StmtBlock};
use crate::error::{PeleError, Result};
use crate::js;
use crate::util::hash::{HashMap, HashSet};

const MAX_SPACES: f64 = 100000.0;

pub fn type_of(type_str: Option<&str>) -> &'static str {
    match type_str.unwrap_or_default() {
        "[]" => "square",
        "()" => "round",
        "(())" => "circle",
        ">]" => "rect_left_inv_arrow",
        "{}" => "diamond",
        "{{}}" => "hexagon",
        "([])" => "stadium",
        "[[]]" => "subroutine",
        "[()]" => "cylinder",
        "((()))" => "doublecircle",
        "[//]" => "lean_right",
        "[\\\\]" => "lean_left",
        "[/\\]" => "trapezoid",
        "[\\/]" => "inv_trapezoid",
        "<[]>" => "block_arrow",
        _ => "na",
    }
}

pub fn edge_end(link: &str) -> &'static str {
    match js::trim(link).chars().next_back() {
        Some('x') => "arrow_cross",
        Some('o') => "arrow_circle",
        Some('>') => "arrow_point",
        _ => "",
    }
}

pub fn edge_start(link: &str) -> &'static str {
    match js::trim(link).chars().next() {
        Some('x') => "arrow_cross",
        Some('o') => "arrow_circle",
        Some('<') => "arrow_point",
        _ => "arrow_open",
    }
}

pub fn edge_thick(link: &str) -> bool {
    link.contains("==")
}

pub fn edge_pattern(link: &str) -> bool {
    link.contains(".-")
}

struct Frame {
    list: std::vec::IntoIter<Stmt>,
    parent: usize,
    children: Vec<usize>,
}

struct Db {
    model: BlockDiagram,
    // Mermaid keeps the root in here too, which makes a block called `root` vanish. Here it stays out.
    by_id: HashMap<String, usize>,
    // Ids that a class or style statement named before any block had them.
    pending: HashSet<String>,
    edge_count: HashMap<String, usize>,
    ids: usize,
    spaces: f64,
}

impl Db {
    fn add(&mut self, block: Block) -> usize {
        self.model.blocks.push(block);
        self.model.blocks.len() - 1
    }

    fn add_style_class(&mut self, id: &str, attributes: &str) {
        let styles = self.model.classes.entry(id.into()).or_default();
        for attribute in attributes.split(',') {
            let fixed = match attribute.find(';') {
                None => js::trim(attribute).to_string(),
                Some(semi) => js::trim(&text!("{}{}", &attribute[..semi], &attribute[semi + 1..])).to_string(),
            };
            styles.push(fixed);
        }
    }

    // Mermaid throws on a style for an unknown id, and a class for one makes the block of that id
    // disappear when it is declared later. Here both wait for the block.
    fn named(&mut self, id: &str) -> usize {
        if let Some(&found) = self.by_id.get(id) {
            return found;
        }
        let block = self.add(Block {
            id: id.into(),
            kind: "na".into(),
            label: String::new(),
            children: Vec::new(),
            columns: -1.0,
            width_in_columns: None,
            directions: None,
            classes: None,
            styles: None,
        });
        self.by_id.insert(id.into(), block);
        self.pending.insert(id.into());
        block
    }

    // Mermaid looks each id up before trimming it, so `class a, b hot` misses b. Here it is trimmed first.
    fn set_css_class(&mut self, ids: &str, class: &str) {
        for id in ids.split(',') {
            let block = self.named(js::trim(id));
            let list = match self.model.blocks[block].classes {
                Some(list) => list,
                None => {
                    self.model.class_lists.push(Vec::new());
                    let list = self.model.class_lists.len() - 1;
                    self.model.blocks[block].classes = Some(list);
                    list
                }
            };
            self.model.class_lists[list].push(class.into());
        }
    }

    fn generate_id(&mut self) -> String {
        self.ids += 1;
        text!("id-{}", self.ids)
    }

    fn block(&mut self, frame: &mut Frame, statement: StmtBlock, space: Option<f64>) -> Result<Option<Frame>> {
        let id = match statement.id {
            Some(id) => id,
            None => self.generate_id(),
        };
        let kind = statement.kind;
        let label = match statement.label {
            Some(label) if !label.is_empty() => label,
            _ if kind == "composite" => String::new(),
            _ => id.clone(),
        };
        let known = self.by_id.get(&id).copied();
        let fresh = known.is_none() || self.pending.remove(&id);
        let (mut classes, mut styles) = (None, None);
        if let (Some(known), false) = (known, fresh) {
            let block = &mut self.model.blocks[known];
            if kind != "na" {
                block.kind = kind.clone();
            }
            if label != id {
                block.label = label.clone();
            }
        } else if let Some(known) = known {
            classes = self.model.blocks[known].classes;
            styles = self.model.blocks[known].styles.clone();
        }
        let block = Block {
            id: id.clone(),
            kind,
            label,
            children: Vec::new(),
            columns: -1.0,
            width_in_columns: statement.width_in_columns,
            directions: statement.directions,
            classes,
            styles,
        };
        let index = self.add(block);
        if fresh {
            self.by_id.insert(id.clone(), index);
        }

        if let Some(width) = space {
            if width > MAX_SPACES - self.spaces {
                return Err(PeleError::limit(text!("A block diagram can hold at most {MAX_SPACES} space blocks.")));
            }
            self.spaces += js::max(width, 0.0);
            let mut j = 0;
            while (j as f64) < width {
                let original = &self.model.blocks[index];
                let copy = Block {
                    id: text!("{id}-{j}"),
                    kind: original.kind.clone(),
                    label: original.label.clone(),
                    children: Vec::new(),
                    columns: original.columns,
                    width_in_columns: original.width_in_columns,
                    directions: original.directions.clone(),
                    classes: original.classes,
                    styles: original.styles.clone(),
                };
                let copy_id = copy.id.clone();
                let copy = self.add(copy);
                self.by_id.insert(copy_id, copy);
                frame.children.push(copy);
                j += 1;
            }
        } else if fresh {
            frame.children.push(index);
        }
        Ok((!statement.children.is_empty()).then(|| Frame { list: statement.children.into_iter(), parent: index, children: Vec::new() }))
    }
}

pub fn set_hierarchy(statements: Vec<Stmt>, ids: usize, title: Option<String>) -> Result<BlockDiagram> {
    let model = BlockDiagram { title, blocks: Vec::new(), edges: Vec::new(), classes: HashMap::default(), class_lists: Vec::new() };
    let mut db = Db { model, by_id: HashMap::default(), pending: HashSet::default(), edge_count: HashMap::default(), ids, spaces: 0.0 };
    let root = db.add(Block {
        id: "root".into(),
        kind: "composite".into(),
        label: String::new(),
        children: Vec::new(),
        columns: -1.0,
        width_in_columns: None,
        directions: None,
        classes: None,
        styles: None,
    });
    let mut stack = vec![Frame { list: statements.into_iter(), parent: root, children: Vec::new() }];
    while let Some(mut frame) = stack.pop() {
        let Some(statement) = frame.list.next() else {
            db.model.blocks[frame.parent].children = frame.children;
            continue;
        };
        let inner = match statement {
            Stmt::ClassDef { id, css } => {
                db.add_style_class(&id, &css);
                None
            }
            Stmt::ApplyClass { ids, class } => {
                db.set_css_class(&ids, &class);
                None
            }
            Stmt::ApplyStyles { id, styles } => {
                if !styles.is_empty() {
                    let block = db.named(&id);
                    db.model.blocks[block].styles = Some(styles.split(',').map(String::from).collect());
                }
                None
            }
            Stmt::Columns(columns) => {
                db.model.blocks[frame.parent].columns = columns;
                None
            }
            Stmt::Edge(mut edge) => {
                let count = db.edge_count.entry(edge.id.clone()).or_insert(0);
                *count += 1;
                edge.id = text!("{count}-{}", edge.id);
                db.model.edges.push(edge);
                None
            }
            Stmt::Space { id, width } => {
                let block = StmtBlock { id: Some(id), label: Some(String::new()), kind: "space".into(), ..StmtBlock::default() };
                db.block(&mut frame, block, Some(width))?
            }
            Stmt::Block(block) => db.block(&mut frame, block, None)?,
        };
        stack.push(frame);
        if let Some(inner) = inner {
            stack.push(inner);
        }
    }
    Ok(db.model)
}
