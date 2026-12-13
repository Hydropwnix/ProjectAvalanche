use std::collections::HashMap;

use super::*;

const MAXSTACK: u32 = 250;
const MAXINDEXRK: u32 = 255;
const MAXARG_BX: u32 = 0x3FFFF;
const BITRK: u32 = 0x100;
pub(super) const LFIELDS_PER_FLUSH: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ins {
    Not,
    Concat,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum K {
    Void,
    Nil,
    True,
    False,
    Const(u32),
    Num(f64),
    Local(u32),
    Upval,
    Global,
    Indexed(u32, u32),
    Jmp,
    Reloc(Ins),
    NonReloc(u32),
    Call(u32),
    Vararg,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct E {
    pub k: K,
    pub t: bool,
    pub f: bool,
}

impl E {
    pub fn new(k: K) -> E {
        E { k, t: false, f: false }
    }

    fn jumps(&self) -> bool {
        self.t || self.f
    }

    fn numeral(&self) -> Option<f64> {
        match self.k {
            K::Num(n) if !self.jumps() => Some(n),
            _ => None,
        }
    }

    pub fn multret(&self) -> bool {
        matches!(self.k, K::Call(_) | K::Vararg)
    }
}

pub(super) struct Regs {
    pub freereg: u32,
    maxstack: u32,
    nk: u32,
    knum: HashMap<u64, u32>,
    kstr: HashMap<Vec<u8>, u32>,
    kbool: [Option<u32>; 2],
    knil: Option<u32>,
}

impl Default for Regs {
    fn default() -> Self {
        Regs {
            freereg: 0,
            maxstack: 2,
            nk: 0,
            knum: HashMap::new(),
            kstr: HashMap::new(),
            kbool: [None; 2],
            knil: None,
        }
    }
}

enum Key<'a> {
    Num(f64),
    Str(&'a [u8]),
    Bool(bool),
    Nil,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Arith {
    Bin(BinOp),
    Unm,
    Len,
}

impl Regs {
    pub fn maxstack(&self) -> u32 {
        self.maxstack
    }

    pub fn constants(&self) -> u32 {
        self.nk
    }
}

impl Parser<'_> {
    fn regs(&mut self) -> &mut Regs {
        &mut self.cur().regs
    }

    fn nactvar(&self) -> u32 {
        self.fs.last().map_or(0, |f| f.active.len() as u32)
    }

    fn addk(&mut self, key: Key<'_>) -> Result<u32, ParseError> {
        let r = self.regs();
        let next = r.nk;
        let found = match &key {
            Key::Num(n) if n.is_nan() => return Err(ParseError::bare("table index is NaN")),
            Key::Num(n) => r.knum.get(&(n + 0.0).to_bits()).copied(),
            Key::Str(s) => r.kstr.get(*s).copied(),
            Key::Bool(b) => r.kbool[usize::from(*b)],
            Key::Nil => r.knil,
        };
        if let Some(i) = found {
            return Ok(i);
        }
        if next >= MAXARG_BX {
            return Err(ParseError::bare("constant table overflow"));
        }
        match key {
            Key::Num(n) => {
                r.knum.insert((n + 0.0).to_bits(), next);
            }
            Key::Str(s) => {
                r.kstr.insert(s.to_vec(), next);
            }
            Key::Bool(b) => r.kbool[usize::from(b)] = Some(next),
            Key::Nil => r.knil = Some(next),
        }
        r.nk += 1;
        Ok(next)
    }

    pub(super) fn k_string(&mut self, s: &Str) -> Result<u32, ParseError> {
        self.addk(Key::Str(s.bytes()))
    }

    pub(super) fn k_number(&mut self, n: f64) -> Result<u32, ParseError> {
        self.addk(Key::Num(n))
    }

    pub(super) fn k_checkstack(&mut self, n: u32) -> Result<(), ParseError> {
        let r = self.regs();
        let newstack = r.freereg.saturating_add(n);
        if newstack > r.maxstack {
            if newstack >= MAXSTACK {
                return Err(self.error("function or expression too complex"));
            }
            self.regs().maxstack = newstack;
        }
        Ok(())
    }

    pub(super) fn k_reserve(&mut self, n: u32) -> Result<(), ParseError> {
        self.k_checkstack(n)?;
        let r = self.regs();
        r.freereg = r.freereg.saturating_add(n);
        Ok(())
    }

    fn k_freereg(&mut self, reg: u32) {
        if reg & BITRK == 0 && reg >= self.nactvar() {
            let r = self.regs();
            r.freereg = r.freereg.saturating_sub(1);
        }
    }

    pub(super) fn k_freeexp(&mut self, e: &E) {
        if let K::NonReloc(reg) = e.k {
            self.k_freereg(reg);
        }
    }

    pub(super) fn k_set_free(&mut self, reg: u32) {
        self.regs().freereg = reg;
    }

    pub(super) fn k_setreturns(&mut self, e: &E) -> Result<(), ParseError> {
        if e.k == K::Vararg { self.k_reserve(1) } else { Ok(()) }
    }

    pub(super) fn k_setoneret(&mut self, e: &mut E) {
        match e.k {
            K::Call(base) => e.k = K::NonReloc(base),
            K::Vararg => e.k = K::Reloc(Ins::Other),
            _ => {}
        }
    }

    pub(super) fn k_dischargevars(&mut self, e: &mut E) {
        match e.k {
            K::Local(reg) => e.k = K::NonReloc(reg),
            K::Upval | K::Global => e.k = K::Reloc(Ins::Other),
            K::Indexed(t, key) => {
                self.k_freereg(key);
                self.k_freereg(t);
                e.k = K::Reloc(Ins::Other);
            }
            K::Vararg | K::Call(_) => self.k_setoneret(e),
            _ => {}
        }
    }

    fn k_discharge2reg(&mut self, e: &mut E, reg: u32) -> Result<(), ParseError> {
        self.k_dischargevars(e);
        match e.k {
            K::Num(n) => {
                self.addk(Key::Num(n))?;
            }
            K::Nil | K::True | K::False | K::Const(_) | K::Reloc(_) | K::NonReloc(_) => {}
            _ => return Ok(()),
        }
        e.k = K::NonReloc(reg);
        Ok(())
    }

    fn k_discharge2anyreg(&mut self, e: &mut E) -> Result<(), ParseError> {
        if !matches!(e.k, K::NonReloc(_)) {
            self.k_reserve(1)?;
            let reg = self.regs().freereg - 1;
            self.k_discharge2reg(e, reg)?;
        }
        Ok(())
    }

    fn k_exp2reg(&mut self, e: &mut E, reg: u32) -> Result<(), ParseError> {
        self.k_discharge2reg(e, reg)?;
        *e = E::new(K::NonReloc(reg));
        Ok(())
    }

    pub(super) fn k_exp2nextreg(&mut self, e: &mut E) -> Result<u32, ParseError> {
        self.k_dischargevars(e);
        self.k_freeexp(e);
        self.k_reserve(1)?;
        let reg = self.regs().freereg - 1;
        self.k_exp2reg(e, reg)?;
        Ok(reg)
    }

    pub(super) fn k_exp2anyreg(&mut self, e: &mut E) -> Result<u32, ParseError> {
        self.k_dischargevars(e);
        if let K::NonReloc(reg) = e.k {
            if !e.jumps() {
                return Ok(reg);
            }
            if reg >= self.nactvar() {
                self.k_exp2reg(e, reg)?;
                return Ok(reg);
            }
        }
        self.k_exp2nextreg(e)
    }

    pub(super) fn k_exp2val(&mut self, e: &mut E) -> Result<(), ParseError> {
        if e.jumps() {
            self.k_exp2anyreg(e)?;
        } else {
            self.k_dischargevars(e);
        }
        Ok(())
    }

    pub(super) fn k_exp2rk(&mut self, e: &mut E) -> Result<u32, ParseError> {
        self.k_exp2val(e)?;
        let key = match e.k {
            K::Num(n) => Some(Key::Num(n)),
            K::True => Some(Key::Bool(true)),
            K::False => Some(Key::Bool(false)),
            K::Nil => Some(Key::Nil),
            K::Const(i) if i <= MAXINDEXRK => return Ok(i | BITRK),
            _ => None,
        };
        if let Some(key) = key
            && self.regs().nk <= MAXINDEXRK
        {
            let i = self.addk(key)?;
            e.k = K::Const(i);
            return Ok(i | BITRK);
        }
        self.k_exp2anyreg(e)
    }

    pub(super) fn k_storevar(&mut self, var: &E, ex: &mut E) -> Result<(), ParseError> {
        match var.k {
            K::Local(reg) => {
                self.k_freeexp(ex);
                return self.k_exp2reg(ex, reg);
            }
            K::Upval | K::Global => {
                self.k_exp2anyreg(ex)?;
            }
            K::Indexed(..) => {
                self.k_exp2rk(ex)?;
            }
            _ => {}
        }
        self.k_freeexp(ex);
        Ok(())
    }

    pub(super) fn k_self(&mut self, e: &mut E, key: &mut E) -> Result<(), ParseError> {
        self.k_exp2anyreg(e)?;
        self.k_freeexp(e);
        let func = self.regs().freereg;
        self.k_reserve(2)?;
        self.k_exp2rk(key)?;
        self.k_freeexp(key);
        *e = E { k: K::NonReloc(func), ..*e };
        Ok(())
    }

    pub(super) fn k_indexed(&mut self, t: &mut E, key: &mut E) -> Result<(), ParseError> {
        let rk = self.k_exp2rk(key)?;
        let reg = match t.k {
            K::NonReloc(r) => r,
            _ => 0,
        };
        t.k = K::Indexed(reg, rk);
        Ok(())
    }

    fn k_jumponcond(&mut self, e: &mut E) -> Result<(), ParseError> {
        if e.k == K::Reloc(Ins::Not) {
            return Ok(());
        }
        self.k_discharge2anyreg(e)?;
        self.k_freeexp(e);
        Ok(())
    }

    pub(super) fn k_goiftrue(&mut self, e: &mut E) -> Result<(), ParseError> {
        self.k_dischargevars(e);
        let jump = match e.k {
            K::Const(_) | K::Num(_) | K::True => false,
            K::False | K::Jmp => true,
            _ => {
                self.k_jumponcond(e)?;
                true
            }
        };
        e.f |= jump;
        e.t = false;
        Ok(())
    }

    pub(super) fn k_goiffalse(&mut self, e: &mut E) -> Result<(), ParseError> {
        self.k_dischargevars(e);
        let jump = match e.k {
            K::Nil | K::False => false,
            K::True | K::Jmp => true,
            _ => {
                self.k_jumponcond(e)?;
                true
            }
        };
        e.t |= jump;
        e.f = false;
        Ok(())
    }

    fn k_codenot(&mut self, e: &mut E) -> Result<(), ParseError> {
        self.k_dischargevars(e);
        match e.k {
            K::Nil | K::False => e.k = K::True,
            K::Const(_) | K::Num(_) | K::True => e.k = K::False,
            K::Reloc(_) | K::NonReloc(_) => {
                self.k_discharge2anyreg(e)?;
                self.k_freeexp(e);
                e.k = K::Reloc(Ins::Not);
            }
            _ => {}
        }
        std::mem::swap(&mut e.t, &mut e.f);
        Ok(())
    }

    fn k_codearith(&mut self, op: Arith, e1: &mut E, e2: &mut E) -> Result<(), ParseError> {
        if let (Some(v1), Some(v2)) = (e1.numeral(), e2.numeral()) {
            let folded = match op {
                Arith::Bin(BinOp::Add) => Some(v1 + v2),
                Arith::Bin(BinOp::Sub) => Some(v1 - v2),
                Arith::Bin(BinOp::Mul) => Some(v1 * v2),
                Arith::Bin(BinOp::Div) => (v2 != 0.0).then(|| v1 / v2),
                Arith::Bin(BinOp::Mod) => (v2 != 0.0).then(|| v1 - (v1 / v2).floor() * v2),
                Arith::Bin(BinOp::Pow) => Some(v1.powf(v2)),
                Arith::Unm => Some(-v1),
                _ => None,
            };
            if let Some(r) = folded {
                e1.k = K::Num(r);
                return Ok(());
            }
        }
        let o2 = if matches!(op, Arith::Unm | Arith::Len) { 0 } else { self.k_exp2rk(e2)? };
        let o1 = self.k_exp2rk(e1)?;
        if o1 > o2 {
            self.k_freeexp(e1);
            self.k_freeexp(e2);
        } else {
            self.k_freeexp(e2);
            self.k_freeexp(e1);
        }
        e1.k = K::Reloc(if op == Arith::Bin(BinOp::Concat) { Ins::Concat } else { Ins::Other });
        Ok(())
    }

    fn k_codecomp(&mut self, e1: &mut E, e2: &mut E) -> Result<(), ParseError> {
        self.k_exp2rk(e1)?;
        self.k_exp2rk(e2)?;
        self.k_freeexp(e2);
        self.k_freeexp(e1);
        e1.k = K::Jmp;
        Ok(())
    }

    pub(super) fn k_prefix(&mut self, op: UnOp, e: &mut E) -> Result<(), ParseError> {
        let mut e2 = E::new(K::Num(0.0));
        match op {
            UnOp::Neg => {
                if e.numeral().is_none() {
                    self.k_exp2anyreg(e)?;
                }
                self.k_codearith(Arith::Unm, e, &mut e2)
            }
            UnOp::Not => self.k_codenot(e),
            UnOp::Len => {
                self.k_exp2anyreg(e)?;
                self.k_codearith(Arith::Len, e, &mut e2)
            }
        }
    }

    pub(super) fn k_infix(&mut self, op: BinOp, v: &mut E) -> Result<(), ParseError> {
        match op {
            BinOp::And => self.k_goiftrue(v),
            BinOp::Or => self.k_goiffalse(v),
            BinOp::Concat => self.k_exp2nextreg(v).map(drop),
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod | BinOp::Pow => {
                if v.numeral().is_none() {
                    self.k_exp2rk(v)?;
                }
                Ok(())
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                self.k_exp2rk(v)?;
                Ok(())
            }
        }
    }

    pub(super) fn k_posfix(&mut self, op: BinOp, e1: &mut E, mut e2: E) -> Result<(), ParseError> {
        match op {
            BinOp::And => {
                self.k_dischargevars(&mut e2);
                e2.f |= e1.f;
                *e1 = e2;
            }
            BinOp::Or => {
                self.k_dischargevars(&mut e2);
                e2.t |= e1.t;
                *e1 = e2;
            }
            BinOp::Concat => {
                self.k_exp2val(&mut e2)?;
                if e2.k == K::Reloc(Ins::Concat) {
                    self.k_freeexp(e1);
                    e1.k = K::Reloc(Ins::Concat);
                } else {
                    self.k_exp2nextreg(&mut e2)?;
                    self.k_codearith(Arith::Bin(op), e1, &mut e2)?;
                }
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => self.k_codecomp(e1, &mut e2)?,
            _ => self.k_codearith(Arith::Bin(op), e1, &mut e2)?,
        }
        Ok(())
    }
}
