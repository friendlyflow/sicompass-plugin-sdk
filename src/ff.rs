//! `.ff` files: a tree of nodes stored as a Merkle tree.
//!
//! `.ff` is sicompass's own file format for anything shaped like a tree: a
//! program's source, a spreadsheet's sheets, columns and cells. The text
//! editor shows any `.ff` file as its tree, and a plugin that gives the tree
//! a meaning (the spreadsheet) reads and writes it through this module.
//!
//! A node's hash covers its children's hashes and its own content:
//!
//! ```text
//! hash = sha256(child_0.hash ‖ … ‖ child_n.hash ‖ sha256(content))
//! ```
//!
//! so a leaf is `sha256(sha256(content))`, and the root's hash changes
//! whenever anything below it does.
//!
//! # On disk
//!
//! A file is exactly one root node, whose content is empty and whose children
//! are what the user sees. Nodes are written depth-first. [`encode`] writes
//! format 2, a four-byte magic ([`MAGIC`]) and then every node as
//!
//! ```text
//! hash          [u8; 32]
//! children_len  u32, little-endian
//! children      children_len nodes
//! content_len   u32, little-endian
//! content       content_len bytes of UTF-8
//! ```
//!
//! Format 1, the first one, had no magic and one byte for each length, so a
//! node held at most 255 children and 255 bytes of content. [`decode`] still
//! reads it: a file without the magic is format 1, and the next save writes it
//! as format 2. The hashes are the same in both, because they cover the
//! content, never the lengths.
//!
//! A node stores no parent: whoever opens the file keeps the path from the
//! root in memory.
//!
//! # Addressing
//!
//! Every node below the root has a **pre-order index**, the tree's line
//! number: node 0 is the root's first child, and the count runs depth-first
//! through the whole tree. The rows [`FfDoc::to_ffon`] makes carry it as
//! `<src=N>`, exactly as a line number does for a text file, and the app hands
//! it back in an edit.

use sha2::{Digest, Sha256};

use crate::ffon::{FfonElement, FfonObject};
use crate::tags;

/// The first four bytes of a format 2 file.
pub const MAGIC: [u8; 4] = *b"FF\0\x02";

/// How deep `decode` nests before it refuses, so a crafted file cannot
/// overflow the stack.
pub const MAX_DEPTH: usize = 256;

/// The fewest bytes a format 2 node takes: its hash and its two lengths.
const MIN_NODE: usize = 32 + 4 + 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfError {
    /// The bytes end in the middle of a node, or claim more than there is.
    Truncated,
    /// There are bytes after the root node.
    TrailingBytes,
    /// A node's content is not UTF-8.
    InvalidUtf8,
    /// Nodes nest deeper than [`MAX_DEPTH`].
    TooDeep,
    /// No node has that index or path (any more).
    NoSuchNode,
    /// A node has more than 4 294 967 295 children, or that many bytes of
    /// content: more than a `u32` can count.
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub hash: [u8; 32],
    pub children: Vec<Node>,
    pub content: String,
}

impl Node {
    /// A childless node, hashed.
    pub fn new(content: impl Into<String>) -> Self {
        let mut node = Node {
            hash: [0; 32],
            children: Vec::new(),
            content: content.into(),
        };
        node.hash = node.computed_hash();
        node
    }

    /// A node with children, hashed.
    pub fn branch(content: impl Into<String>, children: Vec<Node>) -> Self {
        let mut node = Node::new(content);
        node.children = children;
        node.hash = node.computed_hash();
        node
    }

    /// The hash this node should have, from its children's stored hashes.
    fn computed_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        for child in &self.children {
            h.update(child.hash);
        }
        h.update(Sha256::digest(self.content.as_bytes()));
        h.finalize().into()
    }

    /// Recompute every hash in the subtree, bottom-up.
    pub fn rehash(&mut self) {
        for child in &mut self.children {
            child.rehash();
        }
        self.hash = self.computed_hash();
    }

    /// Whether every stored hash in the subtree is the one its children and
    /// content give.
    pub fn verify(&self) -> bool {
        self.children.iter().all(Node::verify) && self.hash == self.computed_hash()
    }

    /// Shown as an enterable object: it has children, or its content ends in
    /// `:` (a branch whose children are still to come).
    pub fn is_branch(&self) -> bool {
        !self.children.is_empty() || self.content.ends_with(':')
    }

    /// The number of nodes in the subtree, this one included.
    pub fn size(&self) -> usize {
        1 + self.children.iter().map(Node::size).sum::<usize>()
    }
}

// ---------------------------------------------------------------------------
// Bytes
// ---------------------------------------------------------------------------

/// `root` as a format 2 file.
pub fn encode(root: &Node) -> Result<Vec<u8>, FfError> {
    let mut out = Vec::from(MAGIC);
    write_node(root, &mut out)?;
    Ok(out)
}

fn length(n: usize) -> Result<[u8; 4], FfError> {
    u32::try_from(n)
        .map(u32::to_le_bytes)
        .map_err(|_| FfError::TooLarge)
}

fn write_node(node: &Node, out: &mut Vec<u8>) -> Result<(), FfError> {
    out.extend_from_slice(&node.hash);
    out.extend_from_slice(&length(node.children.len())?);
    for child in &node.children {
        write_node(child, out)?;
    }
    out.extend_from_slice(&length(node.content.len())?);
    out.extend_from_slice(node.content.as_bytes());
    Ok(())
}

/// The root node in `bytes`, in either format. An empty file is an empty
/// root, so a `.ff` just created in a folder opens.
pub fn decode(bytes: &[u8]) -> Result<Node, FfError> {
    if bytes.is_empty() {
        return Ok(Node::new(""));
    }
    let (format, body) = match bytes.strip_prefix(&MAGIC) {
        Some(rest) => (Format::Two, rest),
        None => (Format::One, bytes),
    };
    let mut pos = 0;
    let root = read_node(body, &mut pos, 0, format)?;
    if pos != body.len() {
        return Err(FfError::TrailingBytes);
    }
    Ok(root)
}

#[derive(Clone, Copy)]
enum Format {
    /// One byte for each length.
    One,
    /// Four bytes, little-endian, for each length.
    Two,
}

fn take<'a>(bytes: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], FfError> {
    let end = pos.checked_add(n).ok_or(FfError::Truncated)?;
    let slice = bytes.get(*pos..end).ok_or(FfError::Truncated)?;
    *pos = end;
    Ok(slice)
}

fn read_len(bytes: &[u8], pos: &mut usize, format: Format) -> Result<usize, FfError> {
    match format {
        Format::One => Ok(take(bytes, pos, 1)?[0] as usize),
        Format::Two => {
            let b: [u8; 4] = take(bytes, pos, 4)?.try_into().unwrap();
            Ok(u32::from_le_bytes(b) as usize)
        }
    }
}

fn read_node(bytes: &[u8], pos: &mut usize, depth: usize, format: Format) -> Result<Node, FfError> {
    if depth >= MAX_DEPTH {
        return Err(FfError::TooDeep);
    }
    let hash: [u8; 32] = take(bytes, pos, 32)?.try_into().unwrap();
    let count = read_len(bytes, pos, format)?;
    // A count no file could hold is refused before anything is allocated
    // for it: every child takes at least `MIN_NODE` bytes.
    if let Format::Two = format
        && count > (bytes.len() - *pos) / MIN_NODE
    {
        return Err(FfError::Truncated);
    }
    let mut children = Vec::with_capacity(count);
    for _ in 0..count {
        children.push(read_node(bytes, pos, depth + 1, format)?);
    }
    let len = read_len(bytes, pos, format)?;
    let content = std::str::from_utf8(take(bytes, pos, len)?)
        .map_err(|_| FfError::InvalidUtf8)?
        .to_owned();
    Ok(Node {
        hash,
        children,
        content,
    })
}

// ---------------------------------------------------------------------------
// The open document
// ---------------------------------------------------------------------------

/// An open `.ff` file. A *path* is a list of child positions from the root
/// (`[]` is the root itself). Every change rehashes the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfDoc {
    pub root: Node,
}

impl FfDoc {
    pub fn new(root: Node) -> Self {
        FfDoc { root }
    }

    pub fn node_at(&self, path: &[usize]) -> Option<&Node> {
        path.iter()
            .try_fold(&self.root, |node, &i| node.children.get(i))
    }

    pub fn node_at_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        path.iter()
            .try_fold(&mut self.root, |node, &i| node.children.get_mut(i))
    }

    /// The pre-order index of the node at `path` (not the root).
    pub fn preorder_of(&self, path: &[usize]) -> Option<usize> {
        let (&last, ancestors) = path.split_last()?;
        let mut n = 0;
        let mut node = &self.root;
        for &i in ancestors {
            n += node
                .children
                .get(..i)?
                .iter()
                .map(Node::size)
                .sum::<usize>()
                + 1;
            node = node.children.get(i)?;
        }
        n += node
            .children
            .get(..last)?
            .iter()
            .map(Node::size)
            .sum::<usize>();
        node.children.get(last).map(|_| n)
    }

    /// The path of the node with pre-order index `n`.
    pub fn path_of(&self, mut n: usize) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        let mut node = &self.root;
        'level: loop {
            for (i, child) in node.children.iter().enumerate() {
                let size = child.size();
                if n < size {
                    path.push(i);
                    if n == 0 {
                        return Some(path);
                    }
                    n -= 1;
                    node = child;
                    continue 'level;
                }
                n -= size;
            }
            return None;
        }
    }

    /// The elements one level shows: the children of the node at `path`, each
    /// `<input><src=N>content</input>`, with their subtrees.
    pub fn to_ffon(&self, path: &[usize]) -> Vec<FfonElement> {
        self.level(path, true)
    }

    /// The children of the node at `path`, as [`FfDoc::to_ffon`] gives them,
    /// but one level only: a branch is an Obj with no children, which the app
    /// asks for when it is opened. For a tree too big to send whole: a column
    /// of a million cells is a million rows the app would otherwise be handed
    /// at every fetch of any level above it.
    pub fn level_to_ffon(&self, path: &[usize]) -> Vec<FfonElement> {
        self.level(path, false)
    }

    fn level(&self, path: &[usize], deep: bool) -> Vec<FfonElement> {
        let Some(parent) = self.node_at(path) else {
            return Vec::new();
        };
        let mut n = if path.is_empty() {
            0
        } else {
            match self.preorder_of(path) {
                Some(p) => p + 1,
                None => return Vec::new(),
            }
        };
        let mut out = Vec::with_capacity(parent.children.len());
        for child in &parent.children {
            out.push(if deep {
                element(child, n)
            } else {
                shallow_element(child, n)
            });
            n += child.size();
        }
        out
    }

    /// The hash of the node at `path` (`[]` is the root, the file's Merkle
    /// root), as lowercase hex.
    pub fn hash_hex(&self, path: &[usize]) -> Option<String> {
        let node = self.node_at(path)?;
        Some(node.hash.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// Set node `n`'s content. `Ok(false)` when it already had it.
    pub fn replace(&mut self, n: usize, text: &str) -> Result<bool, FfError> {
        let path = self.path_of(n).ok_or(FfError::NoSuchNode)?;
        self.replace_at(&path, text)
    }

    /// Set the content of the node at `path`. `Ok(false)` when it already had
    /// it.
    pub fn replace_at(&mut self, path: &[usize], text: &str) -> Result<bool, FfError> {
        let node = self.node_at_mut(path).ok_or(FfError::NoSuchNode)?;
        if node.content == text {
            return Ok(false);
        }
        node.content = text.to_owned();
        self.root.rehash();
        Ok(true)
    }

    /// Put `node` at `pos` among the children of the node at `parent`.
    pub fn insert(&mut self, parent: &[usize], pos: usize, node: Node) -> Result<(), FfError> {
        let at = self.node_at_mut(parent).ok_or(FfError::NoSuchNode)?;
        let pos = pos.min(at.children.len());
        at.children.insert(pos, node);
        self.root.rehash();
        Ok(())
    }

    /// Take the child at `pos` of the node at `parent`, with its subtree.
    pub fn remove(&mut self, parent: &[usize], pos: usize) -> Option<Node> {
        let at = self.node_at_mut(parent)?;
        if pos >= at.children.len() {
            return None;
        }
        let node = at.children.remove(pos);
        self.root.rehash();
        Some(node)
    }

    /// Take node `n` with its subtree: its parent's path, its position, and
    /// the node.
    pub fn delete(&mut self, n: usize) -> Option<(Vec<usize>, usize, Node)> {
        let mut parent = self.path_of(n)?;
        let pos = parent.pop()?;
        let node = self.remove(&parent, pos)?;
        Some((parent, pos, node))
    }

    /// Where the app's `<srcins=M>` lands in the level at `level`, as a
    /// position among that level's children. The app asks for M = N before
    /// node N (Ctrl+I) and M = N + 1 after it (Ctrl+A):
    ///
    /// - node M is a child of this level: before it;
    /// - otherwise, after the child whose index is M − 1. That is Ctrl+A on
    ///   a node with children (M is its first child) or on the last child.
    pub fn srcins_position(&self, level: &[usize], m: usize) -> Option<usize> {
        let parent = self.node_at(level)?;
        let mut n = if level.is_empty() {
            0
        } else {
            self.preorder_of(level)? + 1
        };
        let mut after = None;
        for (i, child) in parent.children.iter().enumerate() {
            if n == m {
                return Some(i);
            }
            if n + 1 == m {
                after = Some(i + 1);
            }
            n += child.size();
        }
        after
    }
}

/// `node`, numbered `n`, as the element the app shows.
fn element_key(node: &Node, n: usize) -> String {
    tags::format_input(&format!(
        "{}{}",
        tags::format_src(n),
        tags::escape(&node.content)
    ))
}

/// `node` as [`element`] makes it, without its children.
fn shallow_element(node: &Node, n: usize) -> FfonElement {
    let key = element_key(node, n);
    if node.is_branch() {
        FfonElement::Obj(FfonObject::new(key))
    } else {
        FfonElement::Str(key)
    }
}

fn element(node: &Node, n: usize) -> FfonElement {
    let key = element_key(node, n);
    if !node.is_branch() {
        return FfonElement::Str(key);
    }
    let mut obj = FfonObject::new(key);
    let mut m = n + 1;
    for child in &node.children {
        obj.push(element(child, m));
        m += child.size();
    }
    FfonElement::Obj(obj)
}

/// `elements` (a level of [`FfDoc::to_ffon`]), and the children of every
/// branch among them, each led by a childless meta row
/// ([`crate::tags::format_meta`]), the way a `.ff`
/// tree is shown in the app. Childless, so the app fetches it every time it is
/// opened, and the hash a provider shows in it ([`FfDoc::hash_hex`]) is never
/// one from before the last edit. `label` is the word for it in the user's language.
pub fn with_meta(elements: Vec<FfonElement>, label: &str) -> Vec<FfonElement> {
    let mut out = Vec::with_capacity(elements.len() + 1);
    out.push(FfonElement::new_obj(crate::tags::format_meta(label)));
    out.extend(elements.into_iter().map(|elem| match elem {
        FfonElement::Obj(mut obj) => {
            obj.children = with_meta(std::mem::take(&mut obj.children), label);
            FfonElement::Obj(obj)
        }
        leaf => leaf,
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One level, with the same keys `to_ffon` gives, and every branch an Obj
    /// with nothing in it yet.
    #[test]
    fn one_level_leaves_the_branches_closed() {
        let doc = FfDoc::new(Node::branch(
            "",
            vec![
                Node::branch("a:", vec![Node::new("x"), Node::new("y")]),
                Node::new("b"),
            ],
        ));
        let keys = |rows: &[FfonElement]| -> Vec<String> {
            rows.iter()
                .map(|e| match e {
                    FfonElement::Str(s) => s.clone(),
                    FfonElement::Obj(o) => o.key.clone(),
                })
                .collect()
        };
        let deep = doc.to_ffon(&[]);
        let level = doc.level_to_ffon(&[]);
        assert_eq!(keys(&level), keys(&deep));
        assert_eq!(
            keys(&level),
            ["<input><src=0>a:</input>", "<input><src=3>b</input>"]
        );
        let FfonElement::Obj(a) = &level[0] else {
            panic!("a branch is an Obj");
        };
        assert!(a.children.is_empty());
        assert!(matches!(level[1], FfonElement::Str(_)));
        // Inside, the numbering goes on where the branch is.
        assert_eq!(keys(&doc.level_to_ffon(&[0])), keys(&doc.to_ffon(&[0])));
        assert_eq!(
            keys(&doc.level_to_ffon(&[0])),
            ["<input><src=1>x</input>", "<input><src=2>y</input>"]
        );
    }

    #[test]
    fn every_level_is_led_by_its_meta() {
        let doc = FfDoc::new(Node::branch(
            "",
            vec![Node::branch("a:", vec![Node::new("x")]), Node::new("b")],
        ));
        let rows = with_meta(doc.to_ffon(&[]), "meta");
        assert_eq!(rows.len(), 3);
        let FfonElement::Obj(meta) = &rows[0] else {
            panic!("the meta is an Obj")
        };
        assert_eq!(meta.key, "<meta>meta");
        assert!(meta.children.is_empty());
        let FfonElement::Obj(a) = &rows[1] else {
            panic!("a branch is an Obj")
        };
        assert_eq!(a.children.len(), 2, "its meta and x");
        assert!(matches!(&a.children[0], FfonElement::Obj(h) if h.key == "<meta>meta"));
        assert!(matches!(&rows[2], FfonElement::Str(_)));
    }

    fn sha(bytes: &[u8]) -> [u8; 32] {
        Sha256::digest(bytes).into()
    }

    /// The root over a tree with one branch:
    ///
    /// ```text
    /// 0 a
    /// 1 b:
    /// 2   c
    /// 3   d
    /// 4 e
    /// ```
    fn sample() -> FfDoc {
        FfDoc::new(Node::branch(
            "",
            vec![
                Node::new("a"),
                Node::branch("b:", vec![Node::new("c"), Node::new("d")]),
                Node::new("e"),
            ],
        ))
    }

    fn contents(doc: &FfDoc, path: &[usize]) -> Vec<String> {
        doc.node_at(path)
            .unwrap()
            .children
            .iter()
            .map(|c| c.content.clone())
            .collect()
    }

    /// The format 1 bytes of `node`, written the way the first encoder did.
    fn format_one(node: &Node) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&node.hash);
        out.push(node.children.len() as u8);
        for child in &node.children {
            out.extend(format_one(child));
        }
        out.push(node.content.len() as u8);
        out.extend_from_slice(node.content.as_bytes());
        out
    }

    #[test]
    fn a_leaf_hashes_the_hash_of_its_content() {
        assert_eq!(Node::new("a").hash, sha(&sha(b"a")));
    }

    #[test]
    fn a_branch_hashes_its_childrens_hashes_then_its_content_hash() {
        let (c, d) = (Node::new("c"), Node::new("d"));
        let mut expected = Vec::new();
        expected.extend_from_slice(&c.hash);
        expected.extend_from_slice(&d.hash);
        expected.extend_from_slice(&sha(b"b:"));
        let b = Node::branch("b:", vec![c, d]);
        assert_eq!(b.hash, sha(&expected));
    }

    #[test]
    fn a_change_below_changes_the_root_hash() {
        let mut doc = sample();
        let before = doc.root.hash;
        assert_eq!(doc.replace(3, "D"), Ok(true));
        assert_ne!(doc.root.hash, before);
        assert!(doc.root.verify());
    }

    #[test]
    fn bytes_are_the_magic_then_the_fields_in_order() {
        let root = Node::branch("", vec![Node::new("hi")]);
        let child = &root.children[0];
        let mut expected = Vec::from(MAGIC);
        expected.extend_from_slice(&root.hash);
        expected.extend_from_slice(&1u32.to_le_bytes());
        expected.extend_from_slice(&child.hash);
        expected.extend_from_slice(&0u32.to_le_bytes());
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(b"hi");
        expected.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(encode(&root).unwrap(), expected);
    }

    #[test]
    fn encode_then_decode_gives_the_same_tree() {
        let doc = sample();
        let bytes = encode(&doc.root).unwrap();
        assert_eq!(decode(&bytes).unwrap(), doc.root);
    }

    #[test]
    fn a_format_one_file_reads_as_the_same_tree_and_saves_as_format_two() {
        let root = sample().root;
        let old = format_one(&root);
        assert_ne!(old[..4], MAGIC);
        let read = decode(&old).unwrap();
        assert_eq!(read, root);
        assert!(read.verify(), "the hashes mean the same in both formats");
        assert_eq!(encode(&read).unwrap()[..4], MAGIC);
    }

    #[test]
    fn a_node_holds_more_than_255_children_and_255_bytes() {
        let mut doc = FfDoc::new(Node::new(""));
        for i in 0..300 {
            doc.insert(&[], i, Node::new(i.to_string())).unwrap();
        }
        let long = "é".repeat(35_000);
        assert_eq!(doc.replace(0, &long), Ok(true));
        let back = decode(&encode(&doc.root).unwrap()).unwrap();
        assert_eq!(back.children.len(), 300);
        assert_eq!(back.children[0].content, long);
        assert_eq!(back.children[299].content, "299");
        assert!(back.verify());
    }

    #[test]
    fn an_empty_file_is_an_empty_root() {
        let root = decode(&[]).unwrap();
        assert!(root.children.is_empty());
        assert_eq!(root.content, "");
        assert!(root.verify());
    }

    #[test]
    fn decode_refuses_damaged_bytes() {
        let bytes = encode(&sample().root).unwrap();
        assert_eq!(decode(&bytes[..bytes.len() - 1]), Err(FfError::Truncated));
        assert_eq!(decode(&bytes[..10]), Err(FfError::Truncated));
        assert_eq!(decode(&MAGIC), Err(FfError::Truncated));
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(decode(&longer), Err(FfError::TrailingBytes));

        let mut bad = encode(&Node::new("x")).unwrap();
        *bad.last_mut().unwrap() = 0xff;
        assert_eq!(decode(&bad), Err(FfError::InvalidUtf8));

        let old = format_one(&sample().root);
        assert_eq!(decode(&old[..old.len() - 1]), Err(FfError::Truncated));
    }

    #[test]
    fn a_claimed_count_or_length_beyond_the_file_is_refused_without_allocating() {
        let mut huge_count = Vec::from(MAGIC);
        huge_count.extend_from_slice(&[0; 32]);
        huge_count.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode(&huge_count), Err(FfError::Truncated));

        let mut huge_len = Vec::from(MAGIC);
        huge_len.extend_from_slice(&[0; 32]);
        huge_len.extend_from_slice(&0u32.to_le_bytes());
        huge_len.extend_from_slice(&u32::MAX.to_le_bytes());
        huge_len.extend_from_slice(b"short");
        assert_eq!(decode(&huge_len), Err(FfError::Truncated));
    }

    #[test]
    fn decode_refuses_nesting_past_the_depth_cap() {
        // MAX_DEPTH + 1 nodes, each the only child of the one before, in
        // both formats.
        let mut one = Vec::new();
        let mut two = Vec::from(MAGIC);
        for _ in 0..=MAX_DEPTH {
            one.extend_from_slice(&[0; 32]);
            one.push(1);
            two.extend_from_slice(&[0; 32]);
            two.extend_from_slice(&1u32.to_le_bytes());
        }
        // Enough bytes after the format 2 chain that the count check passes.
        two.extend(std::iter::repeat_n(0, MIN_NODE * 2));
        assert_eq!(decode(&one), Err(FfError::TooDeep));
        assert_eq!(decode(&two), Err(FfError::TooDeep));
    }

    #[test]
    fn a_flipped_hash_byte_fails_verification() {
        let mut bytes = encode(&sample().root).unwrap();
        bytes[MAGIC.len() + 40] ^= 1; // inside the first child's hash
        let root = decode(&bytes).unwrap();
        assert!(!root.verify());
    }

    #[test]
    fn preorder_indices_and_paths_agree() {
        let doc = sample();
        let paths = [&[0][..], &[1], &[1, 0], &[1, 1], &[2]];
        for (n, path) in paths.iter().enumerate() {
            assert_eq!(doc.preorder_of(path), Some(n), "{path:?}");
            assert_eq!(doc.path_of(n).as_deref(), Some(*path), "{n}");
        }
        assert_eq!(doc.path_of(5), None);
        assert_eq!(doc.preorder_of(&[3]), None);
        assert_eq!(doc.preorder_of(&[]), None);
    }

    #[test]
    fn to_ffon_numbers_every_element_in_preorder() {
        let doc = sample();
        let top = doc.to_ffon(&[]);
        assert_eq!(top[0], FfonElement::new_str("<input><src=0>a</input>"));
        let b = top[1].as_obj().expect("b: is a branch");
        assert_eq!(b.key, "<input><src=1>b:</input>");
        assert_eq!(
            b.children[1],
            FfonElement::new_str("<input><src=3>d</input>")
        );
        assert_eq!(top[2], FfonElement::new_str("<input><src=4>e</input>"));

        let inside = doc.to_ffon(&[1]);
        assert_eq!(inside[0], FfonElement::new_str("<input><src=2>c</input>"));
    }

    #[test]
    fn a_trailing_colon_makes_an_empty_branch() {
        let doc = FfDoc::new(Node::branch(
            "",
            vec![Node::new("todo:"), Node::new("done")],
        ));
        let top = doc.to_ffon(&[]);
        assert!(top[0].as_obj().is_some_and(|o| o.children.is_empty()));
        assert!(top[1].as_str().is_some());
    }

    #[test]
    fn srcins_lands_before_or_after_at_the_current_level() {
        let doc = sample();
        // Ctrl+I on a (0), b (1), e (4): before each.
        assert_eq!(doc.srcins_position(&[], 0), Some(0));
        assert_eq!(doc.srcins_position(&[], 1), Some(1));
        assert_eq!(doc.srcins_position(&[], 4), Some(2));
        // Ctrl+A on b, which has children: 2 is c, inside b, so after b.
        assert_eq!(doc.srcins_position(&[], 2), Some(2));
        // Ctrl+A on the last child.
        assert_eq!(doc.srcins_position(&[], 5), Some(3));
        // Inside b: before c, after c, after d (the last).
        assert_eq!(doc.srcins_position(&[1], 2), Some(0));
        assert_eq!(doc.srcins_position(&[1], 3), Some(1));
        assert_eq!(doc.srcins_position(&[1], 4), Some(2));
        assert_eq!(doc.srcins_position(&[1], 9), None);
    }

    #[test]
    fn replace_at_a_path_changes_that_node_only() {
        let mut doc = sample();
        assert_eq!(doc.replace_at(&[1, 0], "C"), Ok(true));
        assert_eq!(doc.replace_at(&[1, 0], "C"), Ok(false));
        assert_eq!(contents(&doc, &[1]), ["C", "d"]);
        assert_eq!(doc.replace_at(&[7], "x"), Err(FfError::NoSuchNode));
        assert!(doc.root.verify());
    }

    #[test]
    fn delete_takes_the_subtree_and_insert_puts_it_back() {
        let mut doc = sample();
        let original = doc.clone();
        let (parent, pos, node) = doc.delete(1).unwrap();
        assert_eq!((parent.as_slice(), pos), (&[][..], 1));
        assert_eq!(node.children.len(), 2);
        assert_eq!(contents(&doc, &[]), ["a", "e"]);
        assert_eq!(doc.path_of(1).as_deref(), Some(&[1][..]), "e is node 1 now");

        doc.insert(&parent, pos, node).unwrap();
        assert_eq!(doc, original);
    }
}
