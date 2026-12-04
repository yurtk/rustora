//! The blocks of PL/SQL code (BEGIN … END, IF … END IF, LOOP … END LOOP, CASE … END, procedures, package bodies), by
//! their keywords and not by indentation: to mark the one the cursor is in, and to go to its beginning and end.
//!
//! Like the outline, a light scan and not a parser. Code being typed has blocks that are not closed yet: those are left
//! out, and the ones around them are still found.

use crate::outline::{tokens, Tok};

/// A block; all the places are char ranges.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Its first keyword: PROCEDURE, DECLARE, BEGIN, IF, FOR, LOOP, CASE, …
    pub open: (usize, usize),
    /// The keywords between: LOOP of a FOR, ELSIF, ELSE, WHEN of a CASE, EXCEPTION.
    pub mid: Vec<(usize, usize)>,
    /// END, with the IF, LOOP or CASE after it.
    pub close: (usize, usize),
}

impl Block {
    /// The cursor is in the block, or at either end of it.
    pub fn holds(&self, cursor: usize) -> bool { self.open.0 <= cursor && cursor <= self.close.1 }

    /// The cursor is at one of its keywords.
    pub fn touched(&self, cursor: usize) -> bool { self.words().any(|(a, b)| a <= cursor && cursor <= b) }

    pub fn words(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        std::iter::once(self.open).chain(self.mid.iter().copied()).chain(std::iter::once(self.close))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// What has a BEGIN of its own, whose END is its end too: a procedure or function, DECLARE.
    Unit,
    /// What its END closes with or without a BEGIN: a package, a type body, a compound trigger.
    Package,
    Begin, If, Loop, Case,
}

/// A block not closed yet. `begun`: a Unit or Package had its BEGIN; a Begin is the one of the frame around it.
struct Frame { kind: Kind, open: (usize, usize), mid: Vec<(usize, usize)>, begun: bool }

/// The blocks of `text`, inner ones before those around them.
pub fn blocks(text: &str) -> Vec<Block> {
    let src: Vec<char> = text.chars().collect();
    let toks = tokens(&src);
    let word = |k: usize| toks.get(k).filter(|t| !t.quoted).map_or("", |t| t.upper.as_str());
    let at = |t: &Tok| (t.start, t.end);
    let mut out = vec![];
    let mut stack: Vec<Frame> = vec![];
    let mut head = None; // the FOR or WHILE whose LOOP is to come
    let mut k = 0;
    while k < toks.len() {
        let t = &toks[k];
        let prev = if k == 0 { "" } else { word(k - 1) };
        // a statement begins here (`>`: after a <<label>>)
        let first = k == 0 || matches!(prev, ";" | "THEN" | "ELSE" | "LOOP" | "BEGIN" | ">" | "/");
        let open = |kind, open| Frame { kind, open, mid: vec![], begun: false };
        match word(k) {
            // a new statement of a script: what was not closed before it never will be
            "CREATE" => { stack.clear(); head = None; }
            ";" => head = None,
            "PACKAGE" | "TYPE" if matches!(prev, "" | "CREATE" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE") => {
                // (a type's specification is no block)
                if word(k) == "PACKAGE" || word(k + 1) == "BODY" { stack.push(open(Kind::Package, at(t))); }
            }
            "COMPOUND" if word(k + 1) == "TRIGGER" => { stack.push(open(Kind::Package, at(t))); k += 1; }
            "PROCEDURE" | "FUNCTION" => {
                // a body follows IS / AS; a declaration ends with `;`
                let (mut j, mut parens) = (k + 1, 0i32);
                while j < toks.len() {
                    match word(j) { "(" => parens += 1, ")" => parens -= 1, ";" | "IS" | "AS" if parens <= 0 => break, _ => {} }
                    j += 1;
                }
                if matches!(word(j), "IS" | "AS") && !matches!(word(j + 1), "LANGUAGE" | "EXTERNAL") { stack.push(open(Kind::Unit, at(t))); }
                k = j;
            }
            "DECLARE" => stack.push(open(Kind::Unit, at(t))),
            "BEGIN" => {
                let mut f = open(Kind::Begin, at(t));
                if let Some(p) = stack.last_mut().filter(|p| matches!(p.kind, Kind::Unit | Kind::Package) && !p.begun) {
                    p.begun = true;
                    f.begun = true;
                }
                stack.push(f);
            }
            // (not DROP TABLE IF EXISTS)
            "IF" if first => stack.push(open(Kind::If, at(t))),
            // (not OPEN c FOR, SELECT … FOR UPDATE)
            "FOR" | "WHILE" if first => head = Some(at(t)),
            "LOOP" => {
                let mut f = open(Kind::Loop, head.unwrap_or(at(t)));
                if head.take().is_some() { f.mid.push(at(t)); }
                stack.push(f);
            }
            "CASE" => stack.push(open(Kind::Case, at(t))),
            "ELSIF" => if let Some(f) = stack.last_mut().filter(|f| f.kind == Kind::If) { f.mid.push(at(t)); },
            "ELSE" => if let Some(f) = stack.last_mut().filter(|f| matches!(f.kind, Kind::If | Kind::Case)) { f.mid.push(at(t)); },
            "WHEN" => if let Some(f) = stack.last_mut().filter(|f| f.kind == Kind::Case) { f.mid.push(at(t)); },
            // (not the declaration `e EXCEPTION;`)
            "EXCEPTION" if word(k + 1) == "WHEN" => if let Some(f) = stack.last_mut().filter(|f| f.kind == Kind::Begin) { f.mid.push(at(t)); },
            "END" => {
                let mut close = at(t);
                let closes = |kind: Kind| match word(k + 1) {
                    "IF" => kind == Kind::If,
                    "LOOP" => kind == Kind::Loop,
                    "CASE" => kind == Kind::Case,
                    _ => matches!(kind, Kind::Begin | Kind::Case | Kind::Package),
                };
                let found = stack.iter().rposition(|f| closes(f.kind));
                if matches!(word(k + 1), "IF" | "LOOP" | "CASE") { close.1 = toks[k + 1].end; k += 1; }
                if let Some(i) = found {
                    stack.truncate(i + 1); // the ones inside it were not closed
                    let f = stack.pop().unwrap();
                    let shared = f.kind == Kind::Begin && f.begun;
                    out.push(Block { open: f.open, mid: f.mid, close });
                    if shared { if let Some(p) = stack.pop() { out.push(Block { open: p.open, mid: p.mid, close }); } }
                }
            }
            _ => {}
        }
        k += 1;
    }
    out
}

/// The innermost block the cursor is in.
pub fn around(blocks: &[Block], cursor: usize) -> Option<&Block> {
    blocks.iter().filter(|b| b.holds(cursor)).min_by_key(|b| b.close.1 - b.open.0)
}

/// Where the block the cursor is in begins; from there, where the one around it does.
pub fn beginning(blocks: &[Block], cursor: usize) -> Option<usize> {
    blocks.iter().filter(|b| b.holds(cursor) && b.open.0 < cursor).map(|b| b.open.0).max()
}

/// Where the END of the block the cursor is in is; from there, the one of the block around it.
pub fn end(blocks: &[Block], cursor: usize) -> Option<usize> {
    blocks.iter().filter(|b| b.holds(cursor) && b.close.0 > cursor).map(|b| b.close.0).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `first keyword … last one`, with the number of those between, of each block.
    fn shown(text: &str) -> Vec<String> {
        let c: Vec<char> = text.chars().collect();
        let s = |(a, b): (usize, usize)| c[a..b].iter().collect::<String>();
        blocks(text).iter().map(|b| format!("{} {} {}", s(b.open), b.mid.len(), s(b.close))).collect()
    }

    const PKG: &str = "create or replace package body p as
  e exception;
  procedure fwd(a number);
  function f(a number default 1) return number is
    x number;
  begin
    for r in (select case when a = 1 then 2 else 3 end v from dual for update) loop
      if r.v > 1 then
        null;
      elsif r.v = 1 then begin null; end;
      else
        while x < 1 loop x := 1; end loop;
      end if;
    end loop;
    case x when 1 then null; else null; end case;
    return 1;
  exception
    when others then null;
  end f;
begin
  null; -- end
end p;";

    #[test]
    fn nested_blocks() {
        assert_eq!(shown(PKG), ["case 2 end", "begin 0 end", "while 1 end loop", "if 2 end if", "for 1 end loop", "case 2 end case",
            "begin 1 end", "function 0 end", "begin 0 end", "package 0 end"]);
        assert_eq!(shown("DECLARE a number; BEGIN <<l>> LOOP EXIT; END LOOP l; END;\n/\nBEGIN NULL; END;"),
            ["LOOP 0 END LOOP", "BEGIN 0 END", "DECLARE 0 END", "BEGIN 0 END"]);
        assert_eq!(shown("create trigger t for insert on e compound trigger before statement is begin null; end before statement; end t;"),
            ["begin 0 end", "compound 0 end"]);
        assert_eq!(shown("create package p is procedure a; end;"), ["package 0 end"]);
    }

    #[test]
    fn not_blocks() {
        for t in ["drop table if exists t; create type t as object (a number, member function f return number);", "select 'begin' \"BEGIN\" from dual -- end",
            "begin", "end;", "end if;", "open c for select 1 from dual;", "create procedure p as language java name 'x';"] {
            assert!(blocks(t).is_empty(), "{t}");
        }
    }

    #[test]
    fn unfinished_code() {
        // an IF being typed: the blocks around it are there
        assert_eq!(shown("procedure p is begin if a then b; for i in 1..2 loop null; end loop; end;"), ["for 1 end loop", "begin 0 end", "procedure 0 end"]);
        // the next unit of a script does not close the last one's
        assert_eq!(shown("create procedure a is begin null;\n/\ncreate procedure b is begin null; end;"), ["begin 0 end", "procedure 0 end"]);
    }

    #[test]
    fn going() {
        let b = blocks(PKG);
        let find = |s: &str| PKG.find(s).unwrap(); // (the text is ASCII)
        let c = find("x := 1");
        assert_eq!(around(&b, c).unwrap().open.0, find("while"));
        // outwards, a block at a time
        let up: Vec<usize> = std::iter::successors(beginning(&b, c), |&c| beginning(&b, c)).collect();
        assert_eq!(up, [find("while"), find("if r.v"), find("for r"), find("begin\n    for"), find("function f"), find("package")]);
        let down: Vec<usize> = std::iter::successors(end(&b, c), |&c| end(&b, c)).collect();
        assert_eq!(down, [find("end loop;\n      end if"), find("end if"), find("end loop;\n    case"), find("end f"), find("end p")]);
        // and back
        assert_eq!(beginning(&b, find("end if")), Some(find("if r.v")));
        assert_eq!(end(&b, find("if r.v")), Some(find("end if")));
        assert!(around(&b, find("if r.v")).unwrap().touched(find("if r.v") + 2));
        assert_eq!((beginning(&b, 0), end(&b, 0)), (None, None));
    }
}
