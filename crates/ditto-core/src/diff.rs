//! Comparing the text of two clips, for the compare window.
//!
//! Ditto's "Compare" menu saves the two clips as text files and hands them to an external diff
//! program (`CClipCompare`, see [`crate::compare`]). Ditto-RS can do that too, but by default it
//! shows the differences itself, and this is the comparison behind that window.
//!
//! [`compare`] splits both texts into lines, finds the lines they share and describes everything
//! else as differences: lines only the left text has (removed), lines only the right text has
//! (added) and lines both have in a different form (changed), with the words that differ
//! marked. Line endings are compared apart from the lines, so a text with Windows line endings
//! can be compared with one that has Unix line endings; [`TextInfo`] says what each side uses.
//!
//! Two huge or wildly different clips must not freeze the app, so all the work is bounded
//! ([`Limits`]): texts are cut off at a size, and the search for shared lines and words has a
//! budget. When the budget runs out the answer is coarser (more is shown as changed than a
//! full search would show) but still correct, and it says so (`approximate`, `truncated`).

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;

/// What keeps a comparison quick however long or different the two texts are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of each text that are compared. A longer text is cut off there, after a whole
    /// line where it has one.
    pub max_bytes: usize,
    /// Lines of each text that are compared.
    pub max_lines: usize,
    /// Work allowed for finding the lines the texts share: about one unit per pair of lines
    /// looked at. Past it, lines that occur once in each text are matched up first and the
    /// search goes on between them with the same allowance again; what is still not settled
    /// then is shown as changed.
    pub line_work: usize,
    /// The same for the words inside changed lines, for all lines together.
    pub inline_work: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_bytes: 4 * 1024 * 1024, max_lines: 200_000, line_work: 30_000_000, inline_work: 20_000_000 }
    }
}

/// The line endings of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineEndings {
    /// A single line: there is no line ending to speak of.
    None,
    /// Unix: line feed.
    Lf,
    /// Windows: carriage return and line feed.
    Crlf,
    /// Carriage return alone (old Mac OS).
    Cr,
    /// More than one kind.
    Mixed,
}

/// One of the two texts as it was compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TextInfo {
    /// How many of its lines were compared.
    pub lines: usize,
    pub line_endings: LineEndings,
    /// The whole text ends with a line break.
    pub ends_with_line_break: bool,
    /// The text was too long: only its beginning was compared ([`Limits`]).
    pub truncated: bool,
}

/// Part of a line: its text, and whether this is a part the other side does not have.
/// Serialised as `["text", true]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Piece(pub String, pub bool);

/// One row of a difference, as the two columns of the compare window show it. A row with both
/// sides is a changed line, a row with only a left side a removed line, a row with only a right
/// side an added line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The line of the left text, in pieces (none for an empty line).
    pub left: Option<Vec<Piece>>,
    pub right: Option<Vec<Piece>>,
}

/// A stretch of both texts. `left` and `right` are the numbers (from 1) of its first line in
/// each text, or of the line that follows where that text has no line in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    /// Lines both texts have.
    Same { left: usize, right: usize, lines: Vec<String> },
    /// A difference.
    Change { left: usize, right: usize, rows: Vec<Row> },
}

/// The totals shown above the comparison.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Lines both texts have in a different form.
    pub changed: usize,
    /// Lines only the right text has.
    pub added: usize,
    /// Lines only the left text has.
    pub removed: usize,
    /// Lines both texts have.
    pub unchanged: usize,
    /// How many differences ([`Block::Change`]) there are.
    pub differences: usize,
}

/// Two texts compared: a plain structure that the compare window draws.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comparison {
    /// Both texts from top to bottom.
    pub blocks: Vec<Block>,
    pub summary: Summary,
    pub left: TextInfo,
    pub right: TextInfo,
    /// The texts are the same, character for character.
    pub identical: bool,
    /// The texts differ, but only in spaces, tabs and line breaks.
    pub only_whitespace: bool,
    /// A budget of [`Limits`] ran out, so more may be shown as changed than really differs.
    pub approximate: bool,
}

/// Compare two texts within the default [`Limits`].
pub fn compare(left: &str, right: &str) -> Comparison {
    compare_with(left, right, &Limits::default())
}

/// Compare two texts.
pub fn compare_with(left: &str, right: &str, limits: &Limits) -> Comparison {
    let l = Lines::split(left, limits);
    let r = Lines::split(right, limits);
    let identical = left == right;
    let mut out = Comparison {
        blocks: Vec::new(),
        summary: Summary::default(),
        left: l.info(left),
        right: r.info(right),
        identical,
        only_whitespace: false,
        approximate: false,
    };
    if identical {
        out.same(0, 0, &l.lines);
        return out;
    }
    out.only_whitespace = left.chars().filter(|c| !c.is_whitespace()).eq(right.chars().filter(|c| !c.is_whitespace()));

    let mut numbers = HashMap::new();
    let a = numbered(l.lines.iter().copied(), &mut numbers);
    let b = numbered(r.lines.iter().copied(), &mut numbers);
    let shared = shared_lines(&a, &b, numbers.len(), limits.line_work);
    drop(numbers);

    let mut work = Work { left: limits.inline_work, ran_out: false };
    let (mut i, mut j) = (0, 0);
    for (x, y, len) in shared.runs.iter().copied().chain(std::iter::once((a.len(), b.len(), 0))) {
        if x > i || y > j {
            out.change(i, j, change_rows(&l.lines[i..x], &r.lines[j..y], &mut work));
        }
        out.same(x, y, &l.lines[x..x + len]);
        (i, j) = (x + len, y + len);
    }
    out.approximate = shared.approximate || work.ran_out;
    out
}

impl Comparison {
    fn same(&mut self, at_left: usize, at_right: usize, lines: &[&str]) {
        if lines.is_empty() {
            return;
        }
        self.summary.unchanged += lines.len();
        self.blocks.push(Block::Same { left: at_left + 1, right: at_right + 1, lines: lines.iter().map(|l| l.to_string()).collect() });
    }

    fn change(&mut self, at_left: usize, at_right: usize, rows: Vec<Row>) {
        for row in &rows {
            match (&row.left, &row.right) {
                (Some(_), Some(_)) => self.summary.changed += 1,
                (Some(_), None) => self.summary.removed += 1,
                (None, _) => self.summary.added += 1,
            }
        }
        self.summary.differences += 1;
        self.blocks.push(Block::Change { left: at_left + 1, right: at_right + 1, rows });
    }
}

// ---- lines ------------------------------------------------------------------------------

/// A text cut into lines, without their line breaks.
struct Lines<'a> {
    lines: Vec<&'a str>,
    lf: usize,
    crlf: usize,
    cr: usize,
    truncated: bool,
}

impl<'a> Lines<'a> {
    /// A line ends at `\n`, `\r\n` or a lone `\r`. A line break at the very end of the text
    /// ends the last line: it does not start an empty one. An empty text has no lines.
    fn split(text: &'a str, limits: &Limits) -> Self {
        let mut out = Lines { lines: Vec::new(), lf: 0, crlf: 0, cr: 0, truncated: false };
        let mut text = text;
        if text.len() > limits.max_bytes {
            let whole = text.as_bytes();
            let mut cut = limits.max_bytes;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            // Stop after a whole line when there is one, and never between `\r` and `\n`.
            if let Some(line_break) = whole[..cut].iter().rposition(|&c| c == b'\n' || c == b'\r') {
                cut = line_break + 1;
                if whole[line_break] == b'\r' && whole.get(cut) == Some(&b'\n') {
                    cut += 1;
                }
            }
            text = &text[..cut];
            out.truncated = true;
        }
        let bytes = text.as_bytes();
        let (mut start, mut i) = (0, 0);
        while i < bytes.len() {
            let (ending, after) = match bytes[i] {
                b'\n' => (&mut out.lf, i + 1),
                b'\r' if bytes.get(i + 1) == Some(&b'\n') => (&mut out.crlf, i + 2),
                b'\r' => (&mut out.cr, i + 1),
                _ => {
                    i += 1;
                    continue;
                }
            };
            if out.lines.len() >= limits.max_lines {
                break;
            }
            *ending += 1;
            // `\r` and `\n` are single bytes in UTF-8, so these are character boundaries.
            out.lines.push(&text[start..i]);
            start = after;
            i = after;
        }
        if start < bytes.len() {
            if out.lines.len() < limits.max_lines {
                out.lines.push(&text[start..]);
            } else {
                out.truncated = true;
            }
        }
        out
    }

    fn info(&self, whole: &str) -> TextInfo {
        let line_endings = match (self.lf > 0, self.crlf > 0, self.cr > 0) {
            (false, false, false) => LineEndings::None,
            (true, false, false) => LineEndings::Lf,
            (false, true, false) => LineEndings::Crlf,
            (false, false, true) => LineEndings::Cr,
            _ => LineEndings::Mixed,
        };
        TextInfo { lines: self.lines.len(), line_endings, ends_with_line_break: whole.ends_with(['\n', '\r']), truncated: self.truncated }
    }
}

// ---- what two sequences share -----------------------------------------------------------

/// Lines and words are compared as numbers: the same one always gets the same number.
fn numbered<'a>(items: impl Iterator<Item = &'a str>, numbers: &mut HashMap<&'a str, u32>) -> Vec<u32> {
    items
        .map(|item| {
            let next = numbers.len() as u32;
            *numbers.entry(item).or_insert(next)
        })
        .collect()
}

/// A run of items two sequences share: (index in the first, index in the second, length).
type Run = (usize, usize, usize);

fn push_run(runs: &mut Vec<Run>, at_a: usize, at_b: usize, len: usize) {
    if len == 0 {
        return;
    }
    if let Some(last) = runs.last_mut() {
        if last.0 + last.2 == at_a && last.1 + last.2 == at_b {
            last.2 += len;
            return;
        }
    }
    runs.push((at_a, at_b, len));
}

/// Finds the items two sequences share, in order: a longest common subsequence by Myers'
/// O(ND) algorithm in its linear-space form (the search runs from both ends, meets in the
/// middle and carries on in the two halves), so memory stays in proportion to the input
/// whatever the number of differences. The search stops when `work` runs out: what it had not
/// settled by then is left unmatched.
struct Matcher<'s> {
    a: &'s [u32],
    b: &'s [u32],
    /// How far each search has got on each diagonal (one slot per diagonal, from `-b.len()` to
    /// `a.len()`), or -1 where it cannot get.
    forward: Vec<isize>,
    backward: Vec<isize>,
    work: usize,
    exhausted: bool,
    runs: Vec<Run>,
}

impl<'s> Matcher<'s> {
    fn new(a: &'s [u32], b: &'s [u32], work: usize) -> Self {
        let slots = a.len() + b.len() + 1;
        Self { a, b, forward: vec![0; slots], backward: vec![0; slots], work, exhausted: false, runs: Vec::new() }
    }

    fn spend(&mut self, cost: usize) -> bool {
        if self.work > cost {
            self.work -= cost;
            true
        } else {
            self.work = 0;
            false
        }
    }

    /// Match the items of `a[a0..a1]` with those of `b[b0..b1]`.
    fn solve(&mut self, mut a0: usize, mut a1: usize, mut b0: usize, mut b1: usize) {
        let (a, b) = (self.a, self.b);
        let mut head = 0;
        while a0 + head < a1 && b0 + head < b1 && a[a0 + head] == b[b0 + head] {
            head += 1;
        }
        push_run(&mut self.runs, a0, b0, head);
        a0 += head;
        b0 += head;
        let mut tail = 0;
        while a1 - tail > a0 && b1 - tail > b0 && a[a1 - tail - 1] == b[b1 - tail - 1] {
            tail += 1;
        }
        a1 -= tail;
        b1 -= tail;
        if a0 < a1 && b0 < b1 {
            // Both ends differ now, so at least two edits lie between them and the split
            // leaves two smaller boxes: the depth of this recursion is about log2(edits).
            match self.split(a0, a1, b0, b1) {
                Some((x, y)) => {
                    self.solve(a0, x, b0, y);
                    self.solve(x, a1, y, b1);
                }
                None => {
                    self.exhausted = true;
                    // Not searched: at least what is the same at the same place is shared.
                    for (t, (x, y)) in a[a0..a1].iter().zip(&b[b0..b1]).enumerate() {
                        if x == y {
                            push_run(&mut self.runs, a0 + t, b0 + t, 1);
                        }
                    }
                }
            }
        }
        push_run(&mut self.runs, a1, b1, tail);
    }

    /// A point that a shortest edit script for the box passes through, about half-way along
    /// it (the start of Myers' "middle snake"). `None` when the work ran out first.
    ///
    /// A point is (x, y): x items of `a` and y items of `b` into the box. Diagonal k holds
    /// the points with x - y = k. Each round allows both searches one more edit and records
    /// the furthest x they reach on every diagonal; the searches have met when, on the same
    /// diagonal, the two together cover the whole of `a`.
    fn split(&mut self, a0: usize, a1: usize, b0: usize, b1: usize) -> Option<(usize, usize)> {
        let (a, b) = (self.a, self.b);
        let n = (a1 - a0) as isize;
        let m = (b1 - b0) as isize;
        let delta = n - m;
        let odd = delta % 2 != 0;
        let zero = b.len() as isize;
        let slot = |k: isize| (zero + k) as usize;
        // The diagonals each search wrote in its last round: none so far.
        let (mut fwd, mut bwd) = ((1, 0), (1, 0));
        for d in 0..=(n + m + 1) / 2 {
            // After d edits a search is on a diagonal -d, -d + 2, … d, as far as the box has them.
            let lo = (-d).max(-m);
            let lo = if (lo + d) % 2 != 0 { lo + 1 } else { lo };
            let hi = d.min(n);
            let hi = if (hi + d) % 2 != 0 { hi - 1 } else { hi };

            // Forwards from the top left corner of the box.
            let mut k = lo;
            while k <= hi {
                let start = if d == 0 { 0 } else { step(&self.forward, fwd, slot(k), k, n, m) };
                if start >= 0 {
                    let (mut x, mut y) = (start, start - k);
                    while x < n && y < m && a[a0 + x as usize] == b[b0 + y as usize] {
                        x += 1;
                        y += 1;
                    }
                    self.forward[slot(k)] = x;
                    if !self.spend(1 + (x - start) as usize) {
                        return None;
                    }
                    let other = delta - k;
                    if odd && other >= bwd.0 && other <= bwd.1 && self.backward[slot(other)] >= 0 && x + self.backward[slot(other)] >= n {
                        return inside((a0 + start as usize, b0 + (start - k) as usize), (a0, b0), (a1, b1));
                    }
                } else {
                    self.forward[slot(k)] = -1;
                }
                k += 2;
            }
            fwd = (lo, hi);

            // Backwards from the bottom right corner, counting x and y from that end.
            let mut k = lo;
            while k <= hi {
                let start = if d == 0 { 0 } else { step(&self.backward, bwd, slot(k), k, n, m) };
                if start >= 0 {
                    let (mut x, mut y) = (start, start - k);
                    while x < n && y < m && a[a1 - 1 - x as usize] == b[b1 - 1 - y as usize] {
                        x += 1;
                        y += 1;
                    }
                    self.backward[slot(k)] = x;
                    if !self.spend(1 + (x - start) as usize) {
                        return None;
                    }
                    let other = delta - k;
                    if !odd && other >= fwd.0 && other <= fwd.1 && self.forward[slot(other)] >= 0 && x + self.forward[slot(other)] >= n {
                        return inside((a1 - x as usize, b1 - y as usize), (a0, b0), (a1, b1));
                    }
                } else {
                    self.backward[slot(k)] = -1;
                }
                k += 2;
            }
            bwd = (lo, hi);
        }
        None
    }
}

/// Where a search gets to on diagonal `k` with one more edit, before following matching items:
/// one step in `b` from diagonal k + 1 or one step in `a` from diagonal k - 1, whichever gets
/// further, staying inside the box. -1 when neither can be done. `reached` is the search's last
/// round (at `at` for diagonal k) and `written` the diagonals that round wrote.
fn step(reached: &[isize], written: (isize, isize), at: usize, k: isize, n: isize, m: isize) -> isize {
    let from = |diagonal: isize, slot: usize| if diagonal >= written.0 && diagonal <= written.1 { reached[slot] } else { -1 };
    let down = from(k + 1, at + 1);
    let right = from(k - 1, at.wrapping_sub(1));
    let down = if down >= 0 && down - k <= m { down } else { -1 };
    let right = if right >= 0 && right < n { right + 1 } else { -1 };
    down.max(right)
}

/// A split point is only of use strictly inside its box; anything else would never end.
fn inside(point: (usize, usize), top_left: (usize, usize), bottom_right: (usize, usize)) -> Option<(usize, usize)> {
    (point != top_left && point != bottom_right).then_some(point)
}

/// Items that occur exactly once in each sequence, as far as they come in the same order in
/// both: the fixed points of a "patience" diff. Pairs of (index in `a`, index in `b`).
fn anchors(a: &[u32], b: &[u32], ids: usize) -> Vec<(usize, usize)> {
    let mut in_a = vec![0u8; ids];
    let mut in_b = vec![0u8; ids];
    let mut at_b = vec![0usize; ids];
    for &id in a {
        in_a[id as usize] = in_a[id as usize].saturating_add(1);
    }
    for (j, &id) in b.iter().enumerate() {
        in_b[id as usize] = in_b[id as usize].saturating_add(1);
        at_b[id as usize] = j;
    }
    let once: Vec<(usize, usize)> =
        a.iter().enumerate().filter(|&(_, &id)| in_a[id as usize] == 1 && in_b[id as usize] == 1).map(|(i, &id)| (i, at_b[id as usize])).collect();
    // The longest run of them that also goes forwards in `b` (patience sorting): `tails[len]`
    // is the pair that ends the best run of len + 1 pairs so far, `before` what precedes each.
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; once.len()];
    for (p, &(_, j)) in once.iter().enumerate() {
        let len = tails.partition_point(|&t| once[t].1 < j);
        if len > 0 {
            before[p] = Some(tails[len - 1]);
        }
        if len == tails.len() {
            tails.push(p);
        } else {
            tails[len] = p;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(p) = at {
        out.push(once[p]);
        at = before[p];
    }
    out.reverse();
    out
}

struct Shared {
    runs: Vec<Run>,
    /// The work ran out: `runs` are shared items, but perhaps not as many as there are.
    approximate: bool,
    used: usize,
}

/// The items `a` and `b` share, in order. `ids` is larger than every item. If a full search
/// takes more than `work`, the items that occur once on each side are matched up first and
/// only the stretches between them are searched, with `work` again.
fn shared(a: &[u32], b: &[u32], ids: usize, work: usize) -> Shared {
    let mut exact = Matcher::new(a, b, work);
    exact.solve(0, a.len(), 0, b.len());
    let used = work - exact.work;
    if !exact.exhausted {
        return Shared { runs: exact.runs, approximate: false, used };
    }
    let mut coarse = Matcher { work, exhausted: false, runs: Vec::new(), ..exact };
    let (mut i, mut j) = (0, 0);
    for (x, y) in anchors(a, b, ids) {
        coarse.solve(i, x, j, y);
        push_run(&mut coarse.runs, x, y, 1);
        (i, j) = (x + 1, y + 1);
    }
    coarse.solve(i, a.len(), j, b.len());
    let used = used + (work - coarse.work);
    Shared { runs: settle_small_gaps(a, b, coarse.runs), approximate: true, used }
}

/// After a search that ran out of work: every small stretch between two shared items is
/// gone through once more, in full, so that what is left as a difference there has nothing
/// in it that both sides share in the same order. (A stretch is small when its two sides
/// multiply to no more than [`ALIGN_CELLS`]; all of them together are at most 32 steps for
/// every item of the input.)
fn settle_small_gaps(a: &[u32], b: &[u32], runs: Vec<Run>) -> Vec<Run> {
    let mut out = Vec::with_capacity(runs.len());
    // longest[p][q]: how many items a[i + p..x] and b[j + q..y] share.
    let mut longest: Vec<u16> = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (x, y, len) in runs.into_iter().chain(std::iter::once((a.len(), b.len(), 0))) {
        let (n, m) = (x - i, y - j);
        if n > 0 && m > 0 && n * m <= ALIGN_CELLS {
            let at = |p: usize, q: usize| p * (m + 1) + q;
            longest.clear();
            longest.resize((n + 1) * (m + 1), 0);
            for p in (0..n).rev() {
                for q in (0..m).rev() {
                    longest[at(p, q)] = if a[i + p] == b[j + q] { longest[at(p + 1, q + 1)] + 1 } else { longest[at(p + 1, q)].max(longest[at(p, q + 1)]) };
                }
            }
            let (mut p, mut q) = (0, 0);
            while p < n && q < m {
                if a[i + p] == b[j + q] {
                    push_run(&mut out, i + p, j + q, 1);
                    (p, q) = (p + 1, q + 1);
                } else if longest[at(p + 1, q)] >= longest[at(p, q + 1)] {
                    p += 1;
                } else {
                    q += 1;
                }
            }
        }
        push_run(&mut out, x, y, len);
        (i, j) = (x + len, y + len);
    }
    out
}

/// [`shared`] for the lines of two whole texts, where it pays to set aside first what needs no
/// search: the lines both texts begin and end with, and the lines the other text does not have
/// anywhere (they cannot be shared, and two quite different texts are mostly made of them).
fn shared_lines(a: &[u32], b: &[u32], ids: usize, work: usize) -> Shared {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (middle_a, middle_b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut in_a = vec![false; ids];
    let mut in_b = vec![false; ids];
    middle_a.iter().for_each(|&id| in_a[id as usize] = true);
    middle_b.iter().for_each(|&id| in_b[id as usize] = true);
    let kept_a: Vec<usize> = (0..middle_a.len()).filter(|&i| in_b[middle_a[i] as usize]).collect();
    let kept_b: Vec<usize> = (0..middle_b.len()).filter(|&j| in_a[middle_b[j] as usize]).collect();
    let small_a: Vec<u32> = kept_a.iter().map(|&i| middle_a[i]).collect();
    let small_b: Vec<u32> = kept_b.iter().map(|&j| middle_b[j]).collect();

    let found = shared(&small_a, &small_b, ids, work);
    let mut runs = Vec::new();
    push_run(&mut runs, 0, 0, head);
    for (x, y, len) in found.runs {
        for t in 0..len {
            push_run(&mut runs, head + kept_a[x + t], head + kept_b[y + t], 1);
        }
    }
    push_run(&mut runs, a.len() - tail, b.len() - tail, tail);
    Shared { runs, ..found }
}

// ---- the rows of a difference -----------------------------------------------------------

/// Two lines count as one line that changed when they share at least this much of their
/// words, out of 1000. Lines less alike are shown as one line replaced by another.
const ALIKE: u32 = 500;
/// The lines of a difference are matched up by likeness when it has at most this many pairs
/// of lines to look at; in a larger one each line is only held against the one opposite.
const ALIGN_CELLS: usize = 4096;
/// A changed word of more than this many characters is narrowed down to the part that really
/// differs, so that one changed character in a long key or number can be found. Shorter words
/// are marked whole, which is easier to see.
const NARROW_FROM: usize = 16;

/// The work left for the changes inside lines.
struct Work {
    left: usize,
    ran_out: bool,
}

fn whole(line: &str) -> Vec<Piece> {
    if line.is_empty() { Vec::new() } else { vec![Piece(line.to_string(), false)] }
}

/// The rows of one difference: `left` are the lines only the left text has here, `right` those
/// only the right text has.
fn change_rows(left: &[&str], right: &[&str], work: &mut Work) -> Vec<Row> {
    let (n, m) = (left.len(), right.len());
    let removed = |line: &str| Row { left: Some(whole(line)), right: None };
    let added = |line: &str| Row { left: None, right: Some(whole(line)) };
    if n == 0 || m == 0 {
        return left.iter().map(|l| removed(l)).chain(right.iter().map(|r| added(r))).collect();
    }

    // Which left line is the same line as which right line, only changed.
    let mut ids = HashMap::new();
    let pairs: Vec<(usize, usize)> = if n.saturating_mul(m) <= ALIGN_CELLS {
        let ls: Vec<Signature> = left.iter().map(|l| Signature::of(l, &mut ids)).collect();
        let rs: Vec<Signature> = right.iter().map(|r| Signature::of(r, &mut ids)).collect();
        // Every left line is held against every right line: the words of each, once per line
        // opposite, and at most the length of the shorter line when it comes to what the two
        // begin and end with (bytes are quick to compare, so four of them count as one).
        let words = |lines: &[Signature]| lines.iter().map(|line| line.words.len() + line.marks.len()).sum::<usize>();
        let bytes = |lines: &[&str]| lines.iter().map(|line| line.len()).sum::<usize>();
        let ends = n.saturating_mul(bytes(right)).min(m.saturating_mul(bytes(left))) / 4;
        let cost = m.saturating_mul(words(&ls)).saturating_add(n.saturating_mul(words(&rs))).saturating_add(n * m).saturating_add(ends);
        if cost <= work.left {
            work.left -= cost;
            alike_pairs(&ls, &rs)
        } else {
            work.ran_out = true;
            (0..n.min(m)).filter(|&k| likeness(&ls[k], &rs[k]) >= ALIKE).map(|k| (k, k)).collect()
        }
    } else {
        let mut opposite = |k: usize| {
            ids.clear();
            likeness(&Signature::of(left[k], &mut ids), &Signature::of(right[k], &mut ids)) >= ALIKE
        };
        (0..n.min(m)).filter(|&k| opposite(k)).map(|k| (k, k)).collect()
    };

    let mut rows = Vec::with_capacity(n.max(m));
    let (mut i, mut j) = (0, 0);
    for (x, y) in pairs.into_iter().chain(std::iter::once((n, m))) {
        // The lines in between are not alike: they stand side by side as long as both sides
        // have some, and the rest stands alone.
        while i < x && j < y {
            rows.push(Row { left: Some(whole(left[i])), right: Some(whole(right[j])) });
            (i, j) = (i + 1, j + 1);
        }
        rows.extend(left[i..x].iter().map(|l| removed(l)));
        rows.extend(right[j..y].iter().map(|r| added(r)));
        if x < n {
            let (l, r) = changed_parts(left[x], right[y], work);
            rows.push(Row { left: Some(l), right: Some(r) });
        }
        (i, j) = (x + 1, y + 1);
    }
    rows
}

/// What a line is made of, for telling whether two lines are one line that changed: its words
/// (anything with a letter or a digit in it) and its punctuation, both sorted, and the line
/// itself without the white space around it.
struct Signature<'a> {
    words: Vec<u32>,
    marks: Vec<u32>,
    text: &'a str,
}

impl<'a> Signature<'a> {
    fn of(line: &'a str, ids: &mut HashMap<&'a str, u32>) -> Self {
        let (mut words, mut marks) = (Vec::new(), Vec::new());
        for (_, token) in self::words(line) {
            let next = ids.len() as u32;
            let id = *ids.entry(token).or_insert(next);
            if token.chars().any(char::is_alphanumeric) { words.push(id) } else { marks.push(id) }
        }
        words.sort_unstable();
        marks.sort_unstable();
        Signature { words, marks, text: line.trim() }
    }
}

/// How alike two lines are, from 0 to 1000: the share of their words that they have in common
/// (of their punctuation, for lines without words), or the share of the longer line that the
/// two begin and end with in common, whichever is more. The second finds a long word with a
/// change in it: an address, a key, a path.
fn likeness(a: &Signature<'_>, b: &Signature<'_>) -> u32 {
    fn share(a: &[u32], b: &[u32]) -> u32 {
        let (mut i, mut j, mut both) = (0, 0, 0u64);
        while i < a.len() && j < b.len() {
            match a[i].cmp(&b[j]) {
                Ordering::Less => i += 1,
                Ordering::Greater => j += 1,
                Ordering::Equal => (i, j, both) = (i + 1, j + 1, both + 1),
            }
        }
        (2000 * both / ((a.len() + b.len()) as u64).max(1)) as u32
    }
    let by_words = match (a.words.is_empty(), b.words.is_empty()) {
        // Two blank lines: they can only differ in their spaces.
        (true, true) if a.marks.is_empty() && b.marks.is_empty() => 1000,
        (true, true) => share(&a.marks, &b.marks),
        (false, false) => share(&a.words, &b.words),
        _ => 0,
    };
    let (x, y) = (a.text.as_bytes(), b.text.as_bytes());
    let longer = x.len().max(y.len()) as u64;
    if by_words >= ALIKE || longer == 0 {
        return by_words;
    }
    let head = x.iter().zip(y).take_while(|(p, q)| p == q).count();
    let tail = x[head..].iter().rev().zip(y[head..].iter().rev()).take_while(|(p, q)| p == q).count();
    by_words.max((1000 * (head + tail) as u64 / longer) as u32)
}

/// The pairs of lines (index in `left`, index in `right`) that are alike, chosen so that they
/// keep their order and are worth the most together. What a pair is worth grows with the
/// square of its likeness, so one pair of nearly equal lines is preferred to two pairs of
/// lines that are only just alike: a line that was edited is found next to one that was
/// removed and one that was added.
fn alike_pairs(left: &[Signature<'_>], right: &[Signature<'_>]) -> Vec<(usize, usize)> {
    let (n, m) = (left.len(), right.len());
    // 0 for a pair that is not alike.
    let mut worth = vec![0u32; n * m];
    // best[i][j]: the most that left[i..] and right[j..] can be worth.
    let mut best = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let l = likeness(&left[i], &right[j]);
            let w = if l >= ALIKE { (l - ALIKE) * (l - ALIKE) + 1 } else { 0 };
            worth[i * m + j] = w;
            let apart = best[at(i + 1, j)].max(best[at(i, j + 1)]);
            best[at(i, j)] = if w > 0 { apart.max(best[at(i + 1, j + 1)] + w) } else { apart };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        let w = worth[i * m + j];
        if w > 0 && best[at(i, j)] == best[at(i + 1, j + 1)] + w {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[at(i + 1, j)] >= best[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// A line being cut into pieces: byte ranges of it that are changed or not, in order.
struct Pieces<'a> {
    line: &'a str,
    parts: Vec<(usize, usize, bool)>,
}

impl Pieces<'_> {
    fn add(&mut self, start: usize, end: usize, changed: bool) {
        if start >= end {
            return;
        }
        match self.parts.last_mut() {
            Some(last) if last.2 == changed && last.1 == start => last.1 = end,
            _ => self.parts.push((start, end, changed)),
        }
    }

    fn finish(self) -> Vec<Piece> {
        self.parts.into_iter().map(|(start, end, changed)| Piece(self.line[start..end].to_string(), changed)).collect()
    }
}

/// A word of a line: the byte it starts at, and the word.
type Word<'a> = (usize, &'a str);

/// The words of a line with where each starts: words, numbers and single punctuation marks, as
/// Unicode defines word boundaries, which never fall inside an accented letter or an emoji.
/// White space is not a word: it is what lies between them.
///
/// Unicode keeps a full stop or colon between letters inside the word ("e.g", "a:b"). That
/// suits prose, but clips are often code, addresses and file names, so here "basket.items" and
/// "example.com" are three words each. Numbers such as 3.14 stay whole.
fn words(line: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    for (at, word) in line.split_word_bound_indices() {
        if word.chars().all(char::is_whitespace) {
            continue;
        }
        if word.len() == 1 || !word.bytes().any(|c| c == b'.' || c == b':') {
            out.push((at, word));
            continue;
        }
        // In whole characters, so that a mark that sits on a full stop stays with it.
        let parts: Vec<Word<'_>> = word.grapheme_indices(true).collect();
        let digit = |part: Option<&Word<'_>>| part.is_some_and(|p| p.1.len() == 1 && p.1.as_bytes()[0].is_ascii_digit());
        let mut from = 0;
        for (p, &(i, part)) in parts.iter().enumerate() {
            let in_number = digit(p.checked_sub(1).and_then(|before| parts.get(before))) && digit(parts.get(p + 1));
            if (part == "." || part == ":") && !in_number {
                if i > from {
                    out.push((at + from, &word[from..i]));
                }
                out.push((at + i, part));
                from = i + 1;
            }
        }
        if from < word.len() {
            out.push((at + from, &word[from..]));
        }
    }
    out
}

/// Two lines that are alike, each cut into the parts both have and the parts only it has.
///
/// The lines are compared word by word. What lies between two words that both lines have (the
/// words that differ, and the white space) is then held against the same stretch of the other
/// line, so a phrase that was reworded is marked as one phrase.
fn changed_parts(left: &str, right: &str, work: &mut Work) -> (Vec<Piece>, Vec<Piece>) {
    let (lw, rw) = (words(left), words(right));
    let mut ids = HashMap::new();
    let a = numbered(lw.iter().map(|word| word.1), &mut ids);
    let b = numbered(rw.iter().map(|word| word.1), &mut ids);
    // With no work left this still finds what the lines begin and end with, and the words
    // that occur once in each.
    let found = shared(&a, &b, ids.len(), work.left);
    work.left = work.left.saturating_sub(found.used);
    work.ran_out |= found.approximate;

    let mut l = Pieces { line: left, parts: Vec::new() };
    let mut r = Pieces { line: right, parts: Vec::new() };
    // Words done, and bytes done, of each line.
    let (mut i, mut j) = (0, 0);
    let (mut l_done, mut r_done) = (0, 0);
    for (x, y, len) in found.runs.into_iter().chain(std::iter::once((lw.len(), rw.len(), 0))) {
        // Words i..x of the left line and j..y of the right line have no counterpart.
        let l_next = lw.get(x).map_or(left.len(), |word| word.0);
        let r_next = rw.get(y).map_or(right.len(), |word| word.0);
        let lone = (x - i == 1 && y - j == 1).then(|| (lw[i], rw[j]));
        between(&mut l, &mut r, (l_done, l_next), (r_done, r_next), lone);
        // Then the words both lines have, and the white space between those.
        for t in 0..len {
            let ((l_at, l_word), (r_at, r_word)) = (lw[x + t], rw[y + t]);
            if t > 0 {
                between(&mut l, &mut r, (l_done, l_at), (r_done, r_at), None);
            }
            (l_done, r_done) = (l_at + l_word.len(), r_at + r_word.len());
            l.add(l_at, l_done, false);
            r.add(r_at, r_done, false);
        }
        (i, j) = (x + len, y + len);
    }
    (l.finish(), r.finish())
}

/// The stretch `l_range` of the left line against the stretch `r_range` of the right line
/// (bytes from, to): two stretches between words that both lines have. The white space they
/// begin and end with in common is not a change; the rest is, unless the two are equal.
/// `lone` are the words in them when each has exactly one.
fn between(l: &mut Pieces<'_>, r: &mut Pieces<'_>, l_range: (usize, usize), r_range: (usize, usize), lone: Option<(Word<'_>, Word<'_>)>) {
    let (l_text, r_text) = (&l.line[l_range.0..l_range.1], &r.line[r_range.0..r_range.1]);
    if l_text == r_text {
        l.add(l_range.0, l_range.1, false);
        r.add(r_range.0, r_range.1, false);
        return;
    }
    // In whole characters, so that an accent on a space stays with it.
    let space = |(p, q): &(&str, &str)| p == q && p.chars().all(char::is_whitespace);
    let head: usize = l_text.graphemes(true).zip(r_text.graphemes(true)).take_while(space).map(|(p, _)| p.len()).sum();
    let tail: usize = l_text[head..].graphemes(true).rev().zip(r_text[head..].graphemes(true).rev()).take_while(space).map(|(p, _)| p.len()).sum();
    let (l_from, l_to) = (l_range.0 + head, l_range.1 - tail);
    let (r_from, r_to) = (r_range.0 + head, r_range.1 - tail);
    // One long word replaced by another is narrowed down to where the two differ.
    let (same_start, same_end) = match lone {
        Some(((l_at, l_word), (r_at, r_word))) if (l_at, l_at + l_word.len(), r_at, r_at + r_word.len()) == (l_from, l_to, r_from, r_to) => common_ends(l_word, r_word),
        _ => (0, 0),
    };
    l.add(l_range.0, l_from + same_start, false);
    l.add(l_from + same_start, l_to - same_end, true);
    l.add(l_to - same_end, l_range.1, false);
    r.add(r_range.0, r_from + same_start, false);
    r.add(r_from + same_start, r_to - same_end, true);
    r.add(r_to - same_end, r_range.1, false);
}

/// For a long word that was replaced by another: how many bytes the two begin with and end
/// with in common, in whole characters as a reader sees them (grapheme clusters), so that only
/// the middle needs marking. (0, 0) for words short enough to mark whole.
fn common_ends(left: &str, right: &str) -> (usize, usize) {
    // A character is at least a byte, which settles most words without counting characters.
    if left.len().max(right.len()) <= NARROW_FROM {
        return (0, 0);
    }
    if left.graphemes(true).count().max(right.graphemes(true).count()) <= NARROW_FROM {
        return (0, 0);
    }
    let head: usize = left.graphemes(true).zip(right.graphemes(true)).take_while(|(l, r)| l == r).map(|(l, _)| l.len()).sum();
    let (left, right) = (&left[head..], &right[head..]);
    let tail: usize = left.graphemes(true).rev().zip(right.graphemes(true).rev()).take_while(|(l, r)| l == r).map(|(l, _)| l.len()).sum();
    (head, tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- helpers ------------------------------------------------------------------------

    /// Small deterministic random numbers (xorshift), so the tests are the same every run.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn text_of(pieces: &[Piece]) -> String {
        pieces.iter().map(|p| p.0.as_str()).collect()
    }

    /// The changed parts of a line, each in [brackets].
    fn marked(pieces: &[Piece]) -> String {
        pieces.iter().map(|p| if p.1 { format!("[{}]", p.0) } else { p.0.clone() }).collect()
    }

    /// The lines of both texts as the comparison gives them back.
    fn sides(c: &Comparison) -> (Vec<String>, Vec<String>) {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for block in &c.blocks {
            match block {
                Block::Same { left: l, right: r, lines } => {
                    assert_eq!((*l, *r), (left.len() + 1, right.len() + 1), "line numbers of a block");
                    assert!(!lines.is_empty());
                    left.extend(lines.iter().cloned());
                    right.extend(lines.iter().cloned());
                }
                Block::Change { left: l, right: r, rows } => {
                    assert_eq!((*l, *r), (left.len() + 1, right.len() + 1), "line numbers of a block");
                    assert!(!rows.is_empty());
                    for row in rows {
                        assert!(row.left.is_some() || row.right.is_some());
                        left.extend(row.left.as_deref().map(text_of));
                        right.extend(row.right.as_deref().map(text_of));
                    }
                }
            }
        }
        (left, right)
    }

    /// Every comparison must give back exactly the lines it was given, and count them right.
    fn check(left: &str, right: &str, limits: &Limits) -> Comparison {
        let c = compare_with(left, right, limits);
        let (l, r) = sides(&c);
        let want_l = Lines::split(left, limits);
        let want_r = Lines::split(right, limits);
        assert_eq!(l, want_l.lines, "left lines of {left:?} against {right:?}");
        assert_eq!(r, want_r.lines, "right lines of {left:?} against {right:?}");
        let s = c.summary;
        assert_eq!(s.unchanged + s.changed + s.removed, l.len());
        assert_eq!(s.unchanged + s.changed + s.added, r.len());
        assert_eq!(s.differences, c.blocks.iter().filter(|b| matches!(b, Block::Change { .. })).count());
        assert_eq!(c.identical, left == right);
        for pair in c.blocks.windows(2) {
            assert!(!matches!(pair, [Block::Same { .. }, Block::Same { .. }] | [Block::Change { .. }, Block::Change { .. }]), "blocks alternate");
        }
        // Pieces are never empty, and neighbours differ in kind.
        for block in &c.blocks {
            let Block::Change { rows, .. } = block else { continue };
            for pieces in rows.iter().flat_map(|row| [&row.left, &row.right]).flatten() {
                assert!(pieces.iter().all(|p| !p.0.is_empty()));
                assert!(pieces.windows(2).all(|w| w[0].1 != w[1].1), "{pieces:?}");
            }
        }
        c
    }

    fn cmp(left: &str, right: &str) -> Comparison {
        check(left, right, &Limits::default())
    }

    /// The rows of all differences as "left | right" with the changed parts in brackets;
    /// "-" stands for no line on that side.
    fn rows(c: &Comparison) -> Vec<String> {
        let side = |pieces: &Option<Vec<Piece>>| pieces.as_deref().map_or("-".to_string(), marked);
        c.blocks
            .iter()
            .filter_map(|block| match block {
                Block::Change { rows, .. } => Some(rows),
                Block::Same { .. } => None,
            })
            .flatten()
            .map(|row| format!("{} | {}", side(&row.left), side(&row.right)))
            .collect()
    }

    fn counts(c: &Comparison) -> (usize, usize, usize) {
        (c.summary.changed, c.summary.added, c.summary.removed)
    }

    /// The length of a longest common subsequence, the slow and obvious way.
    fn lcs_len(a: &[u32], b: &[u32]) -> usize {
        let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for (i, x) in a.iter().enumerate() {
            for (j, y) in b.iter().enumerate() {
                table[i + 1][j + 1] = if x == y { table[i][j] + 1 } else { table[i][j + 1].max(table[i + 1][j]) };
            }
        }
        table[a.len()][b.len()]
    }

    /// Runs must pair equal items and go forwards in both sequences.
    fn check_runs(a: &[u32], b: &[u32], runs: &[Run]) -> usize {
        let (mut i, mut j, mut total) = (0, 0, 0);
        for &(x, y, len) in runs {
            assert!(len > 0 && x >= i && y >= j, "runs go forwards: {runs:?}");
            assert_eq!(a[x..x + len], b[y..y + len], "runs pair equal items: {runs:?}");
            (i, j, total) = (x + len, y + len, total + len);
        }
        total
    }

    // ---- the search for shared items ----------------------------------------------------

    #[test]
    fn finds_a_longest_common_subsequence_of_every_short_sequence() {
        // Every pair of sequences of up to five items out of three, and up to seven out of two.
        for (alphabet, longest) in [(3u32, 5u32), (2, 7)] {
            let mut all: Vec<Vec<u32>> = vec![Vec::new()];
            let mut from = 0;
            for _ in 0..longest {
                let upto = all.len();
                for s in from..upto {
                    for item in 0..alphabet {
                        let mut next = all[s].clone();
                        next.push(item);
                        all.push(next);
                    }
                }
                from = upto;
            }
            for a in &all {
                for b in &all {
                    let found = shared(a, b, alphabet as usize, usize::MAX);
                    assert!(!found.approximate);
                    assert_eq!(check_runs(a, b, &found.runs), lcs_len(a, b), "{a:?} against {b:?}: {:?}", found.runs);
                    let lines = shared_lines(a, b, alphabet as usize, usize::MAX);
                    assert_eq!(check_runs(a, b, &lines.runs), lcs_len(a, b), "{a:?} against {b:?}: {:?}", lines.runs);
                }
            }
        }
    }

    #[test]
    fn finds_a_longest_common_subsequence_of_random_sequences() {
        let mut random = Random(0x9E37_79B9_7F4A_7C15);
        for round in 0..3000 {
            let alphabet = 1 + random.below(if round % 3 == 0 { 3 } else { 40 });
            let a: Vec<u32> = (0..random.below(60)).map(|_| random.below(alphabet) as u32).collect();
            // Either an edited copy of `a` or something unrelated.
            let b: Vec<u32> = if round % 2 == 0 {
                let mut b = a.clone();
                for _ in 0..random.below(8) {
                    let at = random.below(b.len() + 1);
                    match random.below(3) {
                        0 if at < b.len() => drop(b.remove(at)),
                        1 if at < b.len() => b[at] = random.below(alphabet) as u32,
                        _ => b.insert(at, random.below(alphabet) as u32),
                    }
                }
                b
            } else {
                (0..random.below(60)).map(|_| random.below(alphabet) as u32).collect()
            };
            let found = shared(&a, &b, alphabet, usize::MAX);
            assert!(!found.approximate);
            assert_eq!(check_runs(&a, &b, &found.runs), lcs_len(&a, &b), "{a:?} against {b:?}");
            assert_eq!(check_runs(&a, &b, &shared_lines(&a, &b, alphabet, usize::MAX).runs), lcs_len(&a, &b), "{a:?} against {b:?}");
        }
    }

    #[test]
    fn a_search_that_runs_out_of_work_is_coarser_but_still_right() {
        let mut random = Random(42);
        let mut coarser = 0;
        for _ in 0..400 {
            let a: Vec<u32> = (0..random.below(80)).map(|_| random.below(12) as u32).collect();
            let b: Vec<u32> = (0..random.below(80)).map(|_| random.below(12) as u32).collect();
            let best = lcs_len(&a, &b);
            for work in [0, 1, 5, 30, 200, 2000] {
                let found = shared(&a, &b, 12, work);
                let total = check_runs(&a, &b, &found.runs);
                assert!(total <= best);
                assert!(found.used <= 2 * work, "used {} of {work}", found.used);
                if !found.approximate {
                    assert_eq!(total, best);
                } else if total < best {
                    coarser += 1;
                }
                // Coarser or not, no small stretch between two shared items is left with
                // something in it that both sides share.
                let (mut i, mut j) = (0, 0);
                for (x, y, len) in found.runs.iter().copied().chain(std::iter::once((a.len(), b.len(), 0))) {
                    if (x - i) * (y - j) <= ALIGN_CELLS {
                        assert_eq!(lcs_len(&a[i..x], &b[j..y]), 0, "between {i} and {x}, {j} and {y} of {a:?} and {b:?}: {:?}", found.runs);
                    }
                    (i, j) = (x + len, y + len);
                }
                let lines = shared_lines(&a, &b, 12, work);
                assert!(check_runs(&a, &b, &lines.runs) <= best);
            }
        }
        assert!(coarser > 100, "the small budgets must have been hit: {coarser}");
    }

    #[test]
    fn with_no_work_lines_that_occur_once_still_match_up() {
        // 0..40 against the same with every other line replaced and one line moved.
        let a: Vec<u32> = (0..40).collect();
        let mut b: Vec<u32> = (0..40).map(|i| if i % 2 == 0 { i } else { 100 + i }).collect();
        let moved = b.remove(4);
        b.insert(30, moved);
        let found = shared(&a, &b, 200, 0);
        assert!(found.approximate);
        assert_eq!(found.used, 0);
        // Nineteen of the twenty shared lines keep their order.
        assert_eq!(check_runs(&a, &b, &found.runs), 19);
        assert_eq!(anchors(&a, &b, 200).len(), 19);
        assert!(anchors(&[1, 1, 2], &[2, 1, 1], 3).len() == 1, "repeated lines are no anchors");
        assert!(anchors(&[], &[1], 2).is_empty());
    }

    // ---- lines ---------------------------------------------------------------------------

    #[test]
    fn identical_texts_have_no_differences() {
        let c = cmp("one\ntwo\nthree\n", "one\ntwo\nthree\n");
        assert!(c.identical && !c.only_whitespace && !c.approximate);
        assert_eq!(c.summary, Summary { unchanged: 3, ..Default::default() });
        assert_eq!(c.blocks, vec![Block::Same { left: 1, right: 1, lines: vec!["one".into(), "two".into(), "three".into()] }]);
        assert_eq!(c.left, TextInfo { lines: 3, line_endings: LineEndings::Lf, ends_with_line_break: true, truncated: false });
        assert_eq!(c.left, c.right);
    }

    #[test]
    fn empty_texts() {
        let c = cmp("", "");
        assert!(c.identical);
        assert!(c.blocks.is_empty());
        assert_eq!(c.summary, Summary::default());
        assert_eq!(c.left, TextInfo { lines: 0, line_endings: LineEndings::None, ends_with_line_break: false, truncated: false });

        // One side empty: every line of the other is added or removed, none is "changed".
        let c = cmp("", "one\ntwo");
        assert!(!c.identical);
        assert_eq!(counts(&c), (0, 2, 0));
        assert_eq!(rows(&c), ["- | one", "- | two"]);
        assert_eq!(c.blocks.len(), 1);
        let c = cmp("one\ntwo\n", "");
        assert_eq!(counts(&c), (0, 0, 2));
        assert_eq!(rows(&c), ["one | -", "two | -"]);

        // A text that is only a line break has one empty line.
        let c = cmp("\n", "");
        assert_eq!(counts(&c), (0, 0, 1));
        assert_eq!(rows(&c), [" | -"]);
        assert!(c.only_whitespace);
    }

    #[test]
    fn added_removed_and_changed_lines() {
        let left = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
        let right = "alpha\nbeta two\ngamma\nepsilon\nzeta\n";
        let c = cmp(left, right);
        assert_eq!(counts(&c), (1, 1, 1));
        assert_eq!(c.summary.unchanged, 3);
        assert_eq!(c.summary.differences, 3);
        assert_eq!(rows(&c), ["beta | beta[ two]", "delta | -", "- | zeta"]);
        assert_eq!(
            c.blocks,
            vec![
                Block::Same { left: 1, right: 1, lines: vec!["alpha".into()] },
                Block::Change { left: 2, right: 2, rows: vec![Row { left: Some(vec![Piece("beta".into(), false)]), right: Some(vec![Piece("beta".into(), false), Piece(" two".into(), true)]) }] },
                Block::Same { left: 3, right: 3, lines: vec!["gamma".into()] },
                Block::Change { left: 4, right: 4, rows: vec![Row { left: Some(vec![Piece("delta".into(), false)]), right: None }] },
                Block::Same { left: 5, right: 4, lines: vec!["epsilon".into()] },
                Block::Change { left: 6, right: 5, rows: vec![Row { left: None, right: Some(vec![Piece("zeta".into(), false)]) }] },
            ]
        );
        assert!(!c.identical && !c.only_whitespace && !c.approximate);
    }

    #[test]
    fn the_changed_words_of_a_line_are_marked() {
        let c = cmp("The quick brown fox jumps", "The quick red fox leaps");
        assert_eq!(rows(&c), ["The quick [brown] fox [jumps] | The quick [red] fox [leaps]"]);
        assert_eq!(counts(&c), (1, 0, 0));
        // Punctuation and numbers are words of their own.
        assert_eq!(rows(&cmp("total = 41;", "total = 42;")), ["total = [41]; | total = [42];"]);
        assert_eq!(rows(&cmp("call(a, b)", "call(a, b, c)")), ["call(a, b) | call(a, b[, c])"]);
        assert_eq!(rows(&cmp("see foo(bar)", "see foo[bar]")), ["see foo[(]bar[)] | see foo[[]bar[]]"]);
        // A word is marked whole, however little of it changed.
        assert_eq!(rows(&cmp("the colour red", "the color red")), ["the [colour] red | the [color] red"]);
        // A reworded phrase is marked as one phrase: the spaces inside it are not what the lines share.
        assert_eq!(
            rows(&cmp("The meeting is on Thursday at 3 pm in room 4B", "The meeting has moved to Friday at 10 am in room 4B")),
            ["The meeting [is on Thursday] at [3 pm] in room 4B | The meeting [has moved to Friday] at [10 am] in room 4B"]
        );
        // Words added on one side only leave the other side unmarked.
        assert_eq!(rows(&cmp("we met on a hill", "we met late one night on a hill")), ["we met on a hill | we met [late one night ]on a hill"]);
    }

    #[test]
    fn code_and_addresses_are_words_between_their_full_stops() {
        fn at(line: &str) -> Vec<&str> {
            words(line).into_iter().map(|word| word.1).collect()
        }
        assert_eq!(at("total = basket.items.map(x)"), ["total", "=", "basket", ".", "items", ".", "map", "(", "x", ")"]);
        assert_eq!(at("see www.example.com:8080/a"), ["see", "www", ".", "example", ".", "com", ":", "8080", "/", "a"]);
        assert_eq!(at("key:value std::io a.b."), ["key", ":", "value", "std", ":", ":", "io", "a", ".", "b", "."]);
        // Numbers, versions and times stay whole; so do words with an apostrophe.
        assert_eq!(at("pi is 3.14, v1.2.3 at 10:30, don't"), ["pi", "is", "3.14", ",", "v1.2.3", "at", "10", ":", "30", ",", "don't"]);
        assert_eq!(at("  \t "), Vec::<&str>::new());
        assert_eq!(words("ab  c.d"), [(0, "ab"), (4, "c"), (5, "."), (6, "d")]);

        assert_eq!(rows(&cmp("return amount.toFixed(2);", "return round(amount).toFixed(2);")), ["return amount.toFixed(2); | return [round(]amount[)].toFixed(2);"]);
        assert_eq!(rows(&cmp("open www.example.com now", "open www.example.org now")), ["open www.example.[com] now | open www.example.[org] now"]);
        assert_eq!(rows(&cmp("width: 3.14", "width: 3.15")), ["width: [3.14] | width: [3.15]"]);
    }

    #[test]
    fn lines_that_are_not_alike_are_replaced_without_marks() {
        let c = cmp("keep\napples and pears\nkeep too", "keep\nfn main() {}\nkeep too");
        assert_eq!(rows(&c), ["apples and pears | fn main() {}"]);
        assert_eq!(counts(&c), (1, 0, 0));
        // Sharing only punctuation does not make two lines alike.
        assert_eq!(rows(&cmp("print(x);", "return(y);")), ["print(x); | return(y);"]);
    }

    #[test]
    fn similar_lines_are_matched_up_inside_a_difference() {
        // A line was added above a line that changed: the changed one is found, not the one opposite.
        let c = cmp("start\nlet total = price * count;\nend", "start\n// with tax\nlet total = price * count * tax;\nend");
        assert_eq!(rows(&c), ["- | // with tax", "let total = price * count; | let total = price * count[ * tax];"]);
        assert_eq!(counts(&c), (1, 1, 0));

        // Unlike lines around a pair stand side by side, the surplus alone.
        let left = "a\nsome old words here\nint x = 1;\nmore old stuff\nlast of the old\nz";
        let right = "a\nentirely different\nint x = 2;\nfresh\nz";
        let c = cmp(left, right);
        assert_eq!(
            rows(&c),
            ["some old words here | entirely different", "int x = [1]; | int x = [2];", "more old stuff | fresh", "last of the old | -"]
        );
        assert_eq!(counts(&c), (3, 0, 1));
        assert_eq!(c.summary.differences, 1);

        // One pair of nearly equal lines counts for more than two pairs of lines that are only
        // built alike: Milk changed its price, Biscuits went and Honey came.
        let left = "items:\n{ name: 'Biscuits', price: 1.15 },\n{ name: 'Milk', price: 0.95 },\nend";
        let right = "items:\n{ name: 'Milk', price: 0.99 },\n{ name: 'Honey', price: 4.50 },\nend";
        assert_eq!(
            rows(&cmp(left, right)),
            ["{ name: 'Biscuits', price: 1.15 }, | -", "{ name: 'Milk', price: [0.95] }, | { name: 'Milk', price: [0.99] },", "- | { name: 'Honey', price: 4.50 },"]
        );
    }

    #[test]
    fn a_large_difference_holds_each_line_against_the_one_opposite() {
        // 70 × 70 lines is more than are matched up by likeness.
        let left: String = (0..70).map(|i| format!("old line number {i} here\n")).collect();
        let right: String = (0..70).map(|i| if i == 3 { "something else\n".to_string() } else { format!("new line number {i} there\n") }).collect();
        let c = cmp(&left, &right);
        assert_eq!(counts(&c), (70, 0, 0));
        let rows = rows(&c);
        assert_eq!(rows[0], "[old] line number 0 [here] | [new] line number 0 [there]");
        assert_eq!(rows[3], "old line number 3 here | something else");
        assert!(!c.approximate);
    }

    // ---- line endings and white space ------------------------------------------------------

    #[test]
    fn line_endings_are_compared_apart_from_the_lines() {
        let unix = "one\ntwo\nthree\n";
        let windows = "one\r\ntwo\r\nthree\r\n";
        let c = cmp(unix, windows);
        assert!(!c.identical);
        assert!(c.only_whitespace);
        assert_eq!(c.summary, Summary { unchanged: 3, ..Default::default() });
        assert_eq!(c.blocks.len(), 1);
        assert_eq!(c.left.line_endings, LineEndings::Lf);
        assert_eq!(c.right.line_endings, LineEndings::Crlf);

        // A changed line is found whatever the endings are.
        let c = cmp("one\ntwo\nthree", "one\r\n2\r\nthree\r\n");
        assert_eq!(rows(&c), ["two | 2"]);
        assert_eq!(c.summary.unchanged, 2);
        assert!(!c.left.ends_with_line_break && c.right.ends_with_line_break);
        assert!(!c.only_whitespace);

        for (text, endings, lines) in [
            ("no break", LineEndings::None, 1),
            ("old\rmac\r", LineEndings::Cr, 2),
            ("a\nb\r\nc", LineEndings::Mixed, 3),
            ("a\rb\nc", LineEndings::Mixed, 3),
            ("a\n\rb", LineEndings::Mixed, 3),
            ("\r\n\r\n", LineEndings::Crlf, 2),
            ("\n\n\n", LineEndings::Lf, 3),
        ] {
            let info = cmp(text, "").left;
            assert_eq!((info.line_endings, info.lines), (endings, lines), "{text:?}");
        }
    }

    #[test]
    fn a_line_break_at_the_end_is_not_a_line() {
        let c = cmp("one\ntwo\n", "one\ntwo");
        assert!(!c.identical && c.only_whitespace);
        assert_eq!(c.summary, Summary { unchanged: 2, ..Default::default() });
        assert!(c.left.ends_with_line_break && !c.right.ends_with_line_break);
        // An empty line at the end is one.
        let c = cmp("one\n\n", "one\n");
        assert_eq!(rows(&c), [" | -"]);
        assert_eq!(counts(&c), (0, 0, 1));
    }

    #[test]
    fn white_space_inside_lines_is_a_difference() {
        let c = cmp("if x:\n    return 1\nend", "if x:\n\treturn 1\nend  ");
        assert_eq!(rows(&c), ["[    ]return 1 | [\t]return 1", "end | end[  ]"]);
        assert_eq!(counts(&c), (2, 0, 0));
        assert!(c.only_whitespace && !c.identical);

        // An empty line against a line of spaces.
        let c = cmp("a\n\nb", "a\n   \nb");
        assert_eq!(rows(&c), [" | [   ]"]);
        assert!(c.only_whitespace);

        assert!(!cmp("a b", "a c").only_whitespace);
        assert!(cmp("a b", "ab").only_whitespace);
        assert!(cmp("a\u{a0}b", "a b").only_whitespace, "a no-break space is white space too");
    }

    // ---- Unicode ---------------------------------------------------------------------------

    #[test]
    fn accented_letters_and_emoji_are_never_cut_apart() {
        // "é" as one character and as "e" with a combining accent: the same to the eye, not the same text.
        let c = cmp("un cafe\u{301} noir", "un caf\u{e9} noir");
        assert_eq!(rows(&c), ["un [cafe\u{301}] noir | un [caf\u{e9}] noir"]);

        // A family emoji is several people joined together; changing one changes the whole.
        let family = "👨\u{200d}👩\u{200d}👧";
        let other = "👨\u{200d}👩\u{200d}👦";
        assert_eq!(rows(&cmp(&format!("we are {family} here"), &format!("we are {other} here"))), [format!("we are [{family}] here | we are [{other}] here")]);

        // Skin tones and flags stay whole as well.
        assert_eq!(rows(&cmp("ok 👍🏽 then", "ok 👍🏿 then")), ["ok [👍🏽] then | ok [👍🏿] then"]);
        assert_eq!(rows(&cmp("from 🇬🇧 to 🇫🇷", "from 🇬🇧 to 🇩🇪")), ["from 🇬🇧 to [🇫🇷] | from 🇬🇧 to [🇩🇪]"]);

        // Text without spaces between words is compared character by character.
        assert_eq!(rows(&cmp("日本語のテキスト", "日本語のテスト")), ["日本語の[テキスト] | 日本語の[テスト]"]);
        assert_eq!(rows(&cmp("Привіт, світе", "Привіт, світе!")), ["Привіт, світе | Привіт, світе[!]"]);
        assert_eq!(rows(&cmp("שלום עולם", "שלום לכולם")), ["שלום [עולם] | שלום [לכולם]"]);
    }

    #[test]
    fn a_long_changed_word_is_narrowed_down_to_what_differs() {
        // One character in a long key.
        let c = cmp("key = MIIEvQIBADANBgkqhkiG9w0BAQEFAASC", "key = MIIEvQIBADANBgkqhkiG9w1BAQEFAASC");
        assert_eq!(rows(&c), ["key = MIIEvQIBADANBgkqhkiG9w[0]BAQEFAASC | key = MIIEvQIBADANBgkqhkiG9w[1]BAQEFAASC"]);
        // Something added in the middle of one: nothing to mark on the other side.
        assert_eq!(rows(&cmp("a_rather_long_identifier", "a_rather_very_long_identifier")), ["a_rather_long_identifier | a_rather_[very_]long_identifier"]);
        // The narrowing goes by whole characters: the accent stays with its letter.
        let left = "internationalisation_e\u{301}tendue";
        let right = "internationalisation_e\u{300}tendue";
        assert_eq!(rows(&cmp(left, right)), ["internationalisation_[e\u{301}]tendue | internationalisation_[e\u{300}]tendue"]);
        // Sixteen characters or fewer are marked whole.
        assert_eq!(rows(&cmp("sixteen_letters_", "sixteen_letterz_")), ["[sixteen_letters_] | [sixteen_letterz_]"]);
    }

    #[test]
    fn very_long_lines() {
        // Two lines of 200 000 words that differ in three of them.
        let words: Vec<String> = (0..200_000).map(|i| format!("w{}", i % 977)).collect();
        let mut other = words.clone();
        other[10] = "CHANGED".into();
        other[100_000] = "ALSO".into();
        other.insert(150_000, "NEW".into());
        let (left, right) = (words.join(" "), other.join(" "));
        let c = cmp(&left, &right);
        assert_eq!(counts(&c), (1, 0, 0));
        let Block::Change { rows, .. } = &c.blocks[0] else { panic!("a change") };
        let changed: Vec<&str> = rows[0].right.as_ref().unwrap().iter().filter(|p| p.1).map(|p| p.0.trim()).collect();
        assert_eq!(changed, ["CHANGED", "ALSO", "NEW"]);
        assert!(!c.approximate);

        // One enormous word (no spaces at all) with a change in the middle.
        let left = "x".repeat(300_000);
        let right = format!("{}y{}", "x".repeat(150_000), "x".repeat(149_999));
        let c = cmp(&left, &right);
        let Block::Change { rows, .. } = &c.blocks[0] else { panic!("a change") };
        let pieces = rows[0].right.as_ref().unwrap();
        assert_eq!(pieces.len(), 3);
        assert_eq!((pieces[0].0.len(), pieces[1].clone(), pieces[2].0.len()), (150_000, Piece("y".into(), true), 149_999));
    }

    // ---- limits ----------------------------------------------------------------------------

    #[test]
    fn long_texts_are_cut_off_at_a_line() {
        let limits = Limits { max_bytes: 10, ..Limits::default() };
        // "one\ntwo\nth" is the first ten bytes: the comparison stops after "two".
        let c = check("one\ntwo\nthree\nfour", "one\ntwo\nthree\nfive", &limits);
        assert!(c.left.truncated && c.right.truncated);
        assert_eq!(c.summary, Summary { unchanged: 2, ..Default::default() });
        assert!(!c.identical, "the whole texts are not the same, even if the compared part is");
        assert_eq!(c.left.lines, 2);
        assert!(!c.left.ends_with_line_break, "about the whole text");

        // Within the limit nothing is cut off.
        let c = check("one\ntwo\n", "one\ntwo\nthree\nfour", &limits);
        assert!(!c.left.truncated && c.right.truncated);

        // Never between a carriage return and its line feed…
        let c = check("12345678\r\nabc", "", &Limits { max_bytes: 9, ..Limits::default() });
        assert_eq!((c.left.lines, c.left.line_endings, c.left.truncated), (1, LineEndings::Crlf, true));
        // …and never inside a character. A single line too long is cut where it must be.
        let c = check("ééééééé", "", &Limits { max_bytes: 5, ..Limits::default() });
        assert_eq!(rows(&c), ["éé | -"]);
        assert!(c.left.truncated);

        let c = check("a\nb\nc\nd\n", "a\nb\nc\nd\n", &Limits { max_lines: 2, ..Limits::default() });
        assert!(c.identical && c.left.truncated);
        assert_eq!(c.summary.unchanged, 2);
        // Exactly at the limit is not cut off.
        let c = check("a\nb\n", "a\nb", &Limits { max_lines: 2, ..Limits::default() });
        assert!(!c.left.truncated && !c.right.truncated);
        let c = check("a\nb\nc", "a\nb", &Limits { max_lines: 2, ..Limits::default() });
        assert!(c.left.truncated && !c.right.truncated);

        // Limits of nothing leave nothing to compare, without a panic.
        let none = Limits { max_bytes: 0, max_lines: 0, line_work: 0, inline_work: 0 };
        let c = check("some\ntext", "other\ntext", &none);
        assert!(c.blocks.is_empty() && c.left.truncated && c.right.truncated);
        let c = check("some\ntext", "other\ntext", &Limits { max_bytes: usize::MAX, max_lines: usize::MAX, line_work: 0, inline_work: 0 });
        assert_eq!(c.summary.unchanged, 1);
    }

    #[test]
    fn two_quite_different_texts_need_no_search() {
        // Nothing in common at all: 20 000 lines against 20 000 others, with no work allowed.
        let left: String = (0..20_000).map(|i| format!("left {i}\n")).collect();
        let right: String = (0..20_000).map(|i| format!("right {i}\n")).collect();
        let limits = Limits { line_work: 0, ..Limits::default() };
        let c = check(&left, &right, &limits);
        assert!(!c.approximate, "lines the other text does not have are set aside before the search");
        assert_eq!(counts(&c), (20_000, 0, 0));
        assert_eq!(c.summary.differences, 1);
    }

    #[test]
    fn when_the_work_runs_out_the_comparison_is_coarser_and_says_so() {
        // The same 3000 lines in another order: an exact answer takes millions of steps.
        let mut random = Random(7);
        let lines: Vec<String> = (0..3000).map(|i| format!("line {i}")).collect();
        let mut shuffled = lines.clone();
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, random.below(i + 1));
        }
        let (left, right) = (lines.join("\n"), shuffled.join("\n"));
        let exact = check(&left, &right, &Limits::default());
        assert!(!exact.approximate);
        let coarse = check(&left, &right, &Limits { line_work: 10_000, ..Limits::default() });
        assert!(coarse.approximate);
        assert!(coarse.summary.unchanged > 0, "lines that occur once still match up");
        assert!(coarse.summary.unchanged <= exact.summary.unchanged);

        // The words inside lines have their own allowance.
        let left: String = (0..200).map(|i| format!("{i} the quick brown fox jumps over the lazy dog and runs away\n")).collect();
        let right: String = (0..200).map(|i| format!("{i} the lazy dog jumps over the quick brown fox and runs off\n")).collect();
        assert!(!check(&left, &right, &Limits::default()).approximate);
        let c = check(&left, &right, &Limits { inline_work: 50, ..Limits::default() });
        assert!(c.approximate);
        assert_eq!(counts(&c), (200, 0, 0));
    }

    #[test]
    fn without_work_to_match_lines_up_each_is_held_against_the_one_opposite() {
        let left = "a\nx = 1\ny = 2\nz";
        let right = "a\nnew line\nx = 10\ny = 20\nz";
        assert_eq!(rows(&cmp(left, right)), ["- | new line", "x = [1] | x = [10]", "y = [2] | y = [20]"]);
        let c = check(left, right, &Limits { inline_work: 0, ..Limits::default() });
        assert!(c.approximate);
        assert_eq!(rows(&c), ["x = 1 | new line", "y = 2 | x = 10", "- | y = 20"]);
        // Lines that are alike and opposite each other are still found, and what they begin
        // and end with is still told apart from the middle.
        let c = check("a\nthe first line\nz", "a\nthe second line\nz", &Limits { inline_work: 0, ..Limits::default() });
        assert!(c.approximate);
        assert_eq!(rows(&c), ["the [first] line | the [second] line"]);
    }

    #[test]
    fn huge_texts_are_compared_within_the_time_bound() {
        use std::time::{Duration, Instant};
        // A debug build on a busy machine is many times slower than the app, so the bound is generous:
        // it is there to catch work that grows without limit, which would take minutes.
        let bound = Duration::from_secs(30);
        let limits = Limits::default();
        let timed = |name: &str, left: &str, right: &str| {
            let started = Instant::now();
            let c = compare_with(left, right, &limits);
            let took = started.elapsed();
            println!("{name}: {took:?}, {:?}, approximate: {}", c.summary, c.approximate);
            assert!(took < bound, "{name} took {took:?}");
            c
        };

        // As long as a text may be: the same few lines over and over, in two rhythms. There is
        // nothing to hold on to, which is the worst case for the search.
        let left: String = (0..limits.max_lines).map(|i| ["alpha\n", "beta\n", "gamma\n"][i % 3]).collect();
        let right: String = (0..limits.max_lines).map(|i| ["beta\n", "alpha\n", "gamma\n", "alpha\n", "delta\n"][i % 5]).collect();
        let c = timed("repeated lines", &left, &right);
        assert!(c.approximate);
        assert_eq!(c.left.lines, limits.max_lines);

        // Every line different from the one opposite, in a few characters.
        let left: String = (0..30_000).map(|i| format!("item {i}: value {} and some more text to compare\n", i * 7)).collect();
        let right: String = (0..30_000).map(|i| format!("item {i}: value {} and some more text to compare\n", i * 7 + 1)).collect();
        let c = timed("every line changed", &left, &right);
        assert_eq!(counts(&c), (30_000, 0, 0));

        // Longer than the limit, and a single line.
        let left = "ab ".repeat(limits.max_bytes / 2);
        let right = "ba ".repeat(limits.max_bytes / 2);
        let c = timed("one very long line", &left, &right);
        assert!(c.left.truncated && c.right.truncated);

        // Differences of 64 lines against 64, every line a thousand characters that begin alike:
        // each line is held against each line opposite, as long as the allowance lasts.
        let start = "abcdefghij".repeat(100);
        let side = |mark: &str| -> String { (0..24 * 65).map(|i| if i % 65 == 64 { format!("separator {i}\n") } else { format!("{start}{i:05}{mark}\n") }).collect() };
        let c = timed("long lines that begin alike", &side("left"), &side("right"));
        assert_eq!((c.summary.changed, c.summary.unchanged, c.summary.differences), (24 * 64, 24, 24));
        assert!(c.approximate, "the allowance does not last for all of them");

        // Many lines, shuffled.
        let mut random = Random(99);
        let lines: Vec<String> = (0..60_000).map(|i| format!("row {i}")).collect();
        let mut shuffled = lines.clone();
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, random.below(i + 1));
        }
        timed("shuffled lines", &lines.join("\n"), &shuffled.join("\n"));
    }

    // ---- anything at all -------------------------------------------------------------------

    #[test]
    fn any_two_texts_come_back_whole() {
        // Texts made of awkward pieces: line breaks of every kind, combining marks, joiners,
        // emoji, right-to-left text, control characters.
        let pieces = [
            "a", "b", "word", "Word", " ", "  ", "\t", "\n", "\n", "\r\n", "\r", "é", "e\u{301}", "\u{301}", "\u{200d}", "👨\u{200d}👩\u{200d}👧", "🇬🇧", "🇬", "👍🏽",
            "\u{feff}", "\0", "\u{202e}", "שלום", "日本", "ไทย", "(", ")", ";", "=", "1", "22", "a_long_identifier_name_here", "\u{a0}", "\u{2028}", "x\u{300}\u{301}\u{302}",
        ];
        let mut random = Random(0xD1770);
        let tiny = Limits { max_bytes: 300, max_lines: 12, line_work: 40, inline_work: 60 };
        for round in 0..1500 {
            let make = |random: &mut Random| -> String { (0..random.below(40)).map(|_| pieces[random.below(pieces.len())]).collect() };
            let left = make(&mut random);
            let right = if round % 3 == 0 {
                // An edited copy.
                let mut chars: Vec<char> = left.chars().collect();
                for _ in 0..random.below(5) {
                    let at = random.below(chars.len() + 1);
                    if random.below(2) == 0 && at < chars.len() {
                        chars.remove(at);
                    } else {
                        chars.insert(at, ['x', '\n', ' ', '\u{301}', '\r'][random.below(5)]);
                    }
                }
                chars.into_iter().collect()
            } else {
                make(&mut random)
            };
            check(&left, &right, &Limits::default());
            check(&left, &right, &tiny);
        }
    }

    #[test]
    fn serialises_to_the_shape_the_window_reads() {
        let c = cmp("one\ntwo\n", "one\n2\nthree\r\n");
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "blocks": [
                    { "kind": "same", "left": 1, "right": 1, "lines": ["one"] },
                    { "kind": "change", "left": 2, "right": 2, "rows": [
                        { "left": [["two", false]], "right": [["2", false]] },
                        { "left": null, "right": [["three", false]] },
                    ] },
                ],
                "summary": { "changed": 1, "added": 1, "removed": 0, "unchanged": 1, "differences": 1 },
                "left": { "lines": 2, "line_endings": "lf", "ends_with_line_break": true, "truncated": false },
                "right": { "lines": 3, "line_endings": "mixed", "ends_with_line_break": true, "truncated": false },
                "identical": false,
                "only_whitespace": false,
                "approximate": false,
            })
        );
    }
}
