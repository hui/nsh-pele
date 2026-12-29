use super::parser::{GitAst, Statement};
use super::{CommitType, Direction};
use crate::error::{PeleError, Result};
use crate::svg::root::Accessible;
use crate::value::Config;
use crate::util::hash::HashMap;

pub(super) struct Commit {
    pub id: String,
    pub message: String,
    pub seq: usize,
    pub kind: CommitType,
    pub tags: Vec<String>,
    pub parents: Vec<String>,
    pub branch: String,
    pub custom_type: Option<CommitType>,
    pub custom_id: bool,
}

pub(super) struct Git {
    pub title: Option<String>,
    pub acc: Accessible,
    pub direction: Direction,
    // In the order the ids first appeared; a commit given an id that exists takes its place.
    pub commits: Vec<Commit>,
    // Branch names in drawing order: by `order`, then by creation.
    pub lanes: Vec<String>,
}

fn fail(message: impl Into<String>) -> PeleError {
    PeleError::semantic(message)
}

struct Db {
    commits: Vec<Commit>,
    index: HashMap<String, usize>,
    // The id of each branch's latest commit, or `None` while the branch has none.
    branches: HashMap<String, Option<String>>,
    orders: Vec<(String, f64)>,
    head: Option<String>,
    current: String,
    seq: usize,
}

impl Db {
    fn get(&self, id: &str) -> Option<&Commit> {
        self.index.get(id).map(|&at| &self.commits[at])
    }

    // Mermaid appends seven random hex digits to the sequence number. These digits are derived
    // from the sequence number instead, so the same text always gives the same ids.
    fn next_id(&self) -> String {
        let mut salt = (self.seq as u32).wrapping_add(1);
        loop {
            let id = text!("{}-{}", self.seq, &text!("{:08x}", salt.wrapping_mul(0x9e37_79b1))[..7]);
            if !self.index.contains_key(&id) {
                return id;
            }
            salt = salt.wrapping_add(0x9e37_79b1);
        }
    }

    fn add(&mut self, commit: Commit) {
        self.head = Some(commit.id.clone());
        self.branches.insert(self.current.clone(), Some(commit.id.clone()));
        match self.index.get(&commit.id) {
            Some(&at) => self.commits[at] = commit,
            None => {
                self.index.insert(commit.id.clone(), self.commits.len());
                self.commits.push(commit);
            }
        }
    }

    fn checkout(&mut self, branch: &str) -> Result<()> {
        let Some(id) = self.branches.get(branch) else {
            return Err(fail(text!("Trying to checkout branch which is not yet created. (Help try using \"branch {branch}\")")));
        };
        self.head = id.clone().filter(|id| self.index.contains_key(id));
        self.current = branch.into();
        Ok(())
    }

    fn take_seq(&mut self) -> usize {
        self.seq += 1;
        self.seq - 1
    }

    fn commit(&mut self, id: Option<String>, message: String, kind: CommitType, tags: Vec<String>) {
        let id = id.filter(|id| !id.is_empty()).unwrap_or_else(|| self.next_id());
        let seq = self.take_seq();
        let parents = self.head.iter().cloned().collect();
        let branch = self.current.clone();
        self.add(Commit { id, message, seq, kind, tags, parents, branch, custom_type: None, custom_id: false });
    }

    fn branch(&mut self, name: String, order: f64) -> Result<()> {
        if self.branches.contains_key(&name) {
            return Err(fail(text!(
                "Trying to create an existing branch. (Help: Either use a new name if you want create a new branch or try using \"checkout {name}\")"
            )));
        }
        self.branches.insert(name.clone(), self.head.clone());
        self.orders.push((name.clone(), order));
        self.checkout(&name)
    }

    fn merge(&mut self, other: String, custom_id: String, kind: Option<CommitType>, tags: Vec<String>) -> Result<()> {
        let current = self.current.clone();
        let current_head = self.branches.get(&current).cloned().flatten();
        let other_head = self.branches.get(&other).cloned().flatten();
        let current_commit = current_head.as_deref().and_then(|id| self.get(id));
        let other_commit = other_head.as_deref().and_then(|id| self.get(id));
        if let (Some(current_commit), Some(_)) = (current_commit, other_commit)
            && current_commit.branch == other
        {
            return Err(fail(text!("Cannot merge branch '{other}' into itself.")));
        }
        if current == other {
            return Err(fail("Incorrect usage of \"merge\". Cannot merge a branch to itself"));
        }
        let Some(current_commit) = current_commit else {
            return Err(fail(text!("Incorrect usage of \"merge\". Current branch ({current})has no commits")));
        };
        if !self.branches.contains_key(&other) {
            return Err(fail(text!("Incorrect usage of \"merge\". Branch to be merged ({other}) does not exist")));
        }
        let Some(other_commit) = other_commit else {
            return Err(fail(text!("Incorrect usage of \"merge\". Branch to be merged ({other}) has no commits")));
        };
        if std::ptr::eq(current_commit, other_commit) {
            return Err(fail("Incorrect usage of \"merge\". Both branches have same head"));
        }
        if !custom_id.is_empty() && self.index.contains_key(&custom_id) {
            return Err(fail(text!(
                "Incorrect usage of \"merge\". Commit with id:{custom_id} already exists, use different custom id"
            )));
        }
        let id = if custom_id.is_empty() { self.next_id() } else { custom_id.clone() };
        let seq = self.take_seq();
        let parents = match &self.head {
            None => Vec::new(),
            Some(head) => vec![head.clone(), other_head.unwrap_or_default()],
        };
        self.add(Commit {
            id,
            message: text!("merged branch {other} into {current}"),
            seq,
            kind: CommitType::Merge,
            tags,
            parents,
            branch: current,
            custom_type: kind,
            custom_id: !custom_id.is_empty(),
        });
        Ok(())
    }

    fn cherry_pick(&mut self, source_id: Option<String>, tags: Option<Vec<String>>, parent: Option<String>) -> Result<()> {
        let Some(source) = source_id.filter(|id| !id.is_empty()).and_then(|id| self.get(&id)) else {
            return Err(fail("Incorrect usage of \"cherryPick\". Source commit id should exist and provided"));
        };
        let parent = parent.filter(|parent| !parent.is_empty());
        if parent.as_ref().is_some_and(|parent| !source.parents.contains(parent)) {
            return Err(fail("Invalid operation: The specified parent commit is not an immediate parent of the cherry-picked commit."));
        }
        let merged = source.kind == CommitType::Merge;
        if merged && parent.is_none() {
            return Err(fail(
                "Incorrect usage of cherry-pick: If the source commit is a merge commit, an immediate parent commit must be specified.",
            ));
        }
        if source.branch == self.current {
            return Err(fail("Incorrect usage of \"cherryPick\". Source commit is already on current branch"));
        }
        let current = self.current.clone();
        let current_head = self.branches.get(&current).cloned().flatten();
        if !current_head.is_some_and(|id| self.index.contains_key(&id)) {
            return Err(fail(text!("Incorrect usage of \"cherry-pick\". Current branch ({current})has no commits")));
        }
        let tags = match tags {
            Some(tags) => tags.into_iter().filter(|tag| !tag.is_empty()).collect(),
            None => {
                let from = if merged { text!("|parent:{}", parent.unwrap_or_default()) } else { String::new() };
                vec![text!("cherry-pick:{}{from}", source.id)]
            }
        };
        let message = text!("cherry-picked {} into {current}", source.message);
        let source = source.id.clone();
        let id = self.next_id();
        let seq = self.take_seq();
        let parents = self.head.iter().cloned().chain([source]).collect::<Vec<_>>();
        let parents = if self.head.is_none() { Vec::new() } else { parents };
        self.add(Commit { id, message, seq, kind: CommitType::CherryPick, tags, parents, branch: current, custom_type: None, custom_id: false });
        Ok(())
    }
}

pub(super) fn build_git(ast: GitAst, config: &Config, title: Option<String>) -> Result<Git> {
    let git = config.object("gitGraph");
    let main_name = git.and_then(|g| g.str("mainBranchName")).unwrap_or("main").to_string();
    let main_order = git.and_then(|g| g.number("mainBranchOrder")).unwrap_or(0.0);

    let mut db = Db {
        commits: Vec::new(),
        index: HashMap::default(),
        branches: HashMap::from_iter([(main_name.clone(), None)]),
        orders: vec![(main_name.clone(), main_order)],
        head: None,
        current: main_name,
        seq: 0,
    };
    for statement in ast.statements {
        match statement {
            Statement::Commit { id, message, tags, kind } => {
                db.commit(id, message.unwrap_or_default(), kind.unwrap_or(CommitType::Normal), tags);
            }
            Statement::Branch { name, order } => db.branch(name, order.unwrap_or(0.0))?,
            Statement::Merge { branch, id, tags, kind } => db.merge(branch, id.unwrap_or_default(), kind, tags)?,
            Statement::Checkout(branch) => db.checkout(&branch)?,
            Statement::CherryPick { id, tags, parent } => db.cherry_pick(id, (!tags.is_empty()).then_some(tags), parent)?,
        }
    }

    // A stable insertion sort, which unlike `sort_by` accepts an order that a NaN makes inconsistent.
    let mut lanes: Vec<(String, f64)> = Vec::new();
    for (name, order) in db.orders {
        let at = lanes.iter().rposition(|&(_, before)| (order - before).partial_cmp(&0.0) != Some(std::cmp::Ordering::Less)).map_or(0, |at| at + 1);
        lanes.insert(at, (name, order));
    }

    let (title, acc) = ast.titles.finish(title);
    Ok(Git {
        title,
        acc,
        direction: ast.direction.unwrap_or(Direction::LR),
        commits: db.commits,
        lanes: lanes.into_iter().map(|(name, _)| name).collect(),
    })
}
