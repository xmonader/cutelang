//! Which owner a borrowed object depends on, and what happened to owners on
//! the paths that lead to a statement.

/// Deleted at the end of the statement that creates it.
pub const TEMPORARY: usize = usize::MAX;

#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    /// C++ code of the owning variable or field; empty for a temporary.
    pub code: String,
    /// For messages: `` `name` `` or `a new object`.
    pub text: String,
    /// Number of scopes open where the owner lives, 0 when it outlives the
    /// function.
    pub depth: usize,
    /// For a field: the expression whose field it is, empty for `self`.
    pub base: String,
}

/// Everything that must stay alive for a value to stay valid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Borrow {
    pub owners: Vec<Owner>,
}

impl Borrow {
    pub fn of(code: &str, text: String, depth: usize) -> Borrow {
        Borrow {
            owners: vec![Owner {
                code: code.to_string(),
                text,
                depth,
                base: String::new(),
            }],
        }
    }

    pub fn field(name: &str, base: &str) -> Borrow {
        let mut borrow = Borrow::of(&format!("field:{name}"), format!("`{name}`"), 0);
        borrow.owners[0].base = base.to_string();
        borrow
    }

    pub fn temporary() -> Borrow {
        Borrow::of("", "a new object".into(), TEMPORARY)
    }

    pub fn depth(&self) -> usize {
        self.owners.iter().map(|o| o.depth).max().unwrap_or(0)
    }

    pub fn add(&mut self, other: &Borrow) {
        for owner in &other.owners {
            if !self.owners.contains(owner) {
                self.owners.push(owner.clone());
            }
        }
    }

    /// The first owner that dies before a scope of this depth ends.
    pub fn outlived_by(&self, depth: usize) -> Option<&Owner> {
        self.owners.iter().filter(|o| o.depth > depth).max_by_key(|o| o.depth)
    }

    pub fn depends_on(&self, code: &str) -> bool {
        self.owners.iter().any(|o| o.code == code)
    }
}

/// What is known about one variable at one point of the function.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub moved: bool,
    /// A call took the item out and nothing kept it: that call.
    pub removed: Option<String>,
    /// A field that `init` still has to set.
    pub unset: bool,
    /// The owner it referred to has been replaced or given away.
    pub stale: Option<String>,
    /// Owners in `borrow` that a call since may have taken its object out of.
    pub left: Vec<String>,
    /// An `await` happened since it got an object that nothing is sure to check.
    pub awaited: bool,
    /// An owned object that a new parent keeps alive; `borrow` names it.
    pub kept: bool,
    /// The owned object was put into this list or map, on some path.
    pub given: Option<String>,
    pub borrow: Borrow,
    /// A class instance that something else also keeps alive: that place.
    pub source: Option<Borrow>,
}

impl State {
    pub fn join(&mut self, other: &State) {
        self.moved |= other.moved;
        if self.removed.is_none() {
            self.removed.clone_from(&other.removed);
        }
        self.kept &= other.kept;
        self.unset |= other.unset;
        self.awaited |= other.awaited;
        if self.given.is_none() {
            self.given.clone_from(&other.given);
        }
        for code in &other.left {
            if !self.left.contains(code) {
                self.left.push(code.clone());
            }
        }
        if self.stale.is_none() {
            self.stale.clone_from(&other.stale);
        }
        self.borrow.add(&other.borrow);
        if self.source != other.source {
            self.source = None;
        }
    }
}

/// The states of all variables in scope, by scope.
pub type Flow = Vec<Vec<State>>;

/// Combines two paths; `None` is a path that never gets here.
pub fn join(a: Option<Flow>, b: Option<Flow>) -> Option<Flow> {
    let (mut a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        (a, b) => return a.or(b),
    };
    for (left, right) in a.iter_mut().zip(&b) {
        for (l, r) in left.iter_mut().zip(right) {
            l.join(r);
        }
    }
    Some(a)
}
