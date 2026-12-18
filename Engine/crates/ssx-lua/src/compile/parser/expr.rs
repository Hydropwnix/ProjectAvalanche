use super::code::{E, Ins, K, LFIELDS_PER_FLUSH};
use super::*;

fn binop(t: &Tok) -> Option<(BinOp, u8, u8)> {
    Some(match t {
        Tok::Char(b'+') => (BinOp::Add, 6, 6),
        Tok::Char(b'-') => (BinOp::Sub, 6, 6),
        Tok::Char(b'*') => (BinOp::Mul, 7, 7),
        Tok::Char(b'/') => (BinOp::Div, 7, 7),
        Tok::Char(b'%') => (BinOp::Mod, 7, 7),
        Tok::Char(b'^') => (BinOp::Pow, 10, 9),
        Tok::Concat => (BinOp::Concat, 5, 4),
        Tok::Eq => (BinOp::Eq, 3, 3),
        Tok::Ne => (BinOp::Ne, 3, 3),
        Tok::Char(b'<') => (BinOp::Lt, 3, 3),
        Tok::Le => (BinOp::Le, 3, 3),
        Tok::Char(b'>') => (BinOp::Gt, 3, 3),
        Tok::Ge => (BinOp::Ge, 3, 3),
        Tok::And => (BinOp::And, 2, 2),
        Tok::Or => (BinOp::Or, 1, 1),
        _ => return None,
    })
}

const UNARY_PRIORITY: u8 = 8;

type SubExpr = (Expr, E, Option<(BinOp, u8, u8)>);

impl Parser<'_> {
    pub(super) fn exprlist(&mut self) -> Result<(Vec<Expr>, E), ParseError> {
        let (first, mut e) = self.expr()?;
        let mut v = vec![first];
        while self.test_next(&Tok::Char(b','))? {
            self.k_exp2nextreg(&mut e)?;
            let (x, ex) = self.expr()?;
            v.push(x);
            e = ex;
        }
        Ok((v, e))
    }

    pub(super) fn expr(&mut self) -> Result<(Expr, E), ParseError> {
        self.subexpr(0).map(|(x, e, _)| (x, e))
    }

    fn subexpr(&mut self, limit: u8) -> Result<SubExpr, ParseError> {
        self.enter()?;
        let line = self.tok_end;
        let un = match self.tok.tok {
            Tok::Not => Some(UnOp::Not),
            Tok::Char(b'-') => Some(UnOp::Neg),
            Tok::Char(b'#') => Some(UnOp::Len),
            _ => None,
        };
        let (mut x, mut e) = if let Some(op) = un {
            self.advance()?;
            let (x, mut e, _) = self.subexpr(UNARY_PRIORITY)?;
            self.k_prefix(op, &mut e)?;
            (fold_unary(op, x, line), e)
        } else {
            self.simple_expr()?
        };
        let mut links = Vec::new();
        let mut op = binop(&self.tok.tok);
        while let Some((o, left, right)) = op {
            if left <= limit {
                break;
            }
            let line = self.tok_end;
            self.advance()?;
            self.k_infix(o, &mut e)?;
            let (rhs, e2, next) = self.subexpr(right)?;
            self.k_posfix(o, &mut e, e2)?;
            links.push((o, rhs, line));
            op = next;
        }
        if !links.is_empty() {
            x = Expr::Chain(Box::new(x), links);
        }
        self.leave();
        Ok((x, e, op))
    }

    fn simple_expr(&mut self) -> Result<(Expr, E), ParseError> {
        let r = match &self.tok.tok {
            Tok::Num(n) => (Expr::Num(*n), E::new(K::Num(*n))),
            Tok::Str(s) => {
                let s = Str::new(s);
                let k = self.k_string(&s)?;
                (Expr::Str(s), E::new(K::Const(k)))
            }
            Tok::Nil => (Expr::Nil, E::new(K::Nil)),
            Tok::True => (Expr::True, E::new(K::True)),
            Tok::False => (Expr::False, E::new(K::False)),
            Tok::Dots => {
                let fs = self.cur();
                if !fs.f.is_vararg {
                    return Err(self.error("cannot use '...' outside a vararg function"));
                }
                fs.f.needs_arg = false;
                (Expr::Vararg, E::new(K::Vararg))
            }
            Tok::Char(b'{') => return self.constructor(),
            Tok::Function => {
                let line = self.tok_end;
                self.advance()?;
                let f = self.body(false, line)?;
                return Ok((Expr::Func(Box::new(f)), E::new(K::Reloc(Ins::Other))));
            }
            _ => return self.primary_expr(),
        };
        self.advance()?;
        Ok(r)
    }

    pub(super) fn single_var_e(&mut self, name: Str) -> Result<(Expr, E), ParseError> {
        let x = self.single_var(name)?;
        let e = match &x {
            Expr::Local(id) => {
                let slot = self.cur().f.locals.get(*id as usize).map_or(0, |l| l.slot);
                E::new(K::Local(u32::from(slot)))
            }
            Expr::Upval(_) => E::new(K::Upval),
            Expr::Global(n) => {
                self.k_string(n)?;
                E::new(K::Global)
            }
            _ => E::new(K::Void),
        };
        Ok((x, e))
    }

    fn prefix_expr(&mut self) -> Result<(Expr, E), ParseError> {
        match self.tok.tok {
            Tok::Name(_) => {
                let n = self.name()?;
                self.single_var_e(n)
            }
            Tok::Char(b'(') => {
                let line = self.tok_end;
                self.advance()?;
                let (x, mut e) = self.expr()?;
                self.check_match(&Tok::Char(b')'), &Tok::Char(b'('), line)?;
                self.k_dischargevars(&mut e);
                Ok((Expr::Paren(Box::new(x)), e))
            }
            _ => Err(self.error("unexpected symbol")),
        }
    }

    pub(super) fn name_const(&mut self) -> Result<(Str, E), ParseError> {
        let n = self.name()?;
        let k = self.k_string(&n)?;
        Ok((n, E::new(K::Const(k))))
    }

    fn index_expr(&mut self) -> Result<(Expr, E), ParseError> {
        self.advance()?;
        let (k, mut ke) = self.expr()?;
        self.k_exp2val(&mut ke)?;
        self.check_next(&Tok::Char(b']'))?;
        Ok((k, ke))
    }

    pub(super) fn primary_expr(&mut self) -> Result<(Expr, E), ParseError> {
        let (x, mut e) = self.prefix_expr()?;
        let mut sufs = Vec::new();
        loop {
            let line = self.tok_end;
            match self.tok.tok {
                Tok::Char(b'.') => {
                    self.k_exp2anyreg(&mut e)?;
                    self.advance()?;
                    let (k, mut ke) = self.name_const()?;
                    self.k_indexed(&mut e, &mut ke)?;
                    sufs.push(Suffix::Index(Expr::Str(k), line));
                }
                Tok::Char(b'[') => {
                    self.k_exp2anyreg(&mut e)?;
                    let (k, mut ke) = self.index_expr()?;
                    self.k_indexed(&mut e, &mut ke)?;
                    sufs.push(Suffix::Index(k, line));
                }
                Tok::Char(b':') => {
                    self.advance()?;
                    let (m, mut ke) = self.name_const()?;
                    self.k_self(&mut e, &mut ke)?;
                    let args = self.func_args(&mut e)?;
                    sufs.push(Suffix::Method(m, args, line));
                }
                Tok::Char(b'(') | Tok::Str(_) | Tok::Char(b'{') => {
                    self.k_exp2nextreg(&mut e)?;
                    let args = self.func_args(&mut e)?;
                    sufs.push(Suffix::Call(args, line));
                }
                _ => return Ok((if sufs.is_empty() { x } else { Expr::Suffixed(Box::new(x), sufs) }, e)),
            }
        }
    }

    fn func_args(&mut self, f: &mut E) -> Result<Vec<Expr>, ParseError> {
        let line = self.tok_end;
        let (args, mut ae) = match &self.tok.tok {
            Tok::Str(s) => {
                let s = Str::new(s);
                let k = self.k_string(&s)?;
                self.advance()?;
                (vec![Expr::Str(s)], E::new(K::Const(k)))
            }
            Tok::Char(b'{') => {
                let (t, te) = self.constructor()?;
                (vec![t], te)
            }
            Tok::Char(b'(') => {
                if line != self.last_line {
                    return Err(self.error("ambiguous syntax (function call x new statement)"));
                }
                self.advance()?;
                let r = if self.tok.tok == Tok::Char(b')') {
                    (Vec::new(), E::new(K::Void))
                } else {
                    let (args, e) = self.exprlist()?;
                    self.k_setreturns(&e)?;
                    (args, e)
                };
                self.check_match(&Tok::Char(b')'), &Tok::Char(b'('), line)?;
                r
            }
            _ => return Err(self.error("function arguments expected")),
        };
        let base = match f.k {
            K::NonReloc(r) => r,
            _ => 0,
        };
        if !ae.multret() && ae.k != K::Void {
            self.k_exp2nextreg(&mut ae)?;
        }
        *f = E::new(K::Call(base));
        self.k_set_free(base + 1);
        Ok(args)
    }

    fn constructor(&mut self) -> Result<(Expr, E), ParseError> {
        let line = self.tok_end;
        let mut t = E::new(K::Reloc(Ins::Other));
        let base = self.k_exp2nextreg(&mut t)?;
        self.check_next(&Tok::Char(b'{'))?;
        let mut items = Vec::new();
        let mut v = E::new(K::Void);
        let mut tostore = 0u32;
        loop {
            if self.tok.tok == Tok::Char(b'}') {
                break;
            }
            if v.k != K::Void {
                self.k_exp2nextreg(&mut v)?;
                v = E::new(K::Void);
                if tostore == LFIELDS_PER_FLUSH {
                    self.k_set_free(base + 1);
                    tostore = 0;
                }
            }
            let rec = match self.tok.tok {
                Tok::Name(_) => self.peek()? == &Tok::Char(b'='),
                Tok::Char(b'[') => true,
                _ => false,
            };
            if rec {
                let reg = self.cur().regs.freereg;
                let (key, mut ke) = if self.tok.tok == Tok::Char(b'[') {
                    let (k, ke) = self.index_expr()?;
                    (Ok(k), ke)
                } else {
                    let (n, ke) = self.name_const()?;
                    (Err(n), ke)
                };
                self.check_next(&Tok::Char(b'='))?;
                self.k_exp2rk(&mut ke)?;
                let (val, mut ve) = self.expr()?;
                self.k_exp2rk(&mut ve)?;
                self.k_set_free(reg);
                items.push(match key {
                    Ok(k) => TableItem::Keyed(k, val),
                    Err(n) => TableItem::Named(n, val),
                });
            } else {
                let (x, e) = self.expr()?;
                items.push(TableItem::Pos(x));
                v = e;
                tostore += 1;
            }
            if !(self.test_next(&Tok::Char(b','))? || self.test_next(&Tok::Char(b';'))?) {
                break;
            }
        }
        self.check_match(&Tok::Char(b'}'), &Tok::Char(b'{'), line)?;
        if tostore > 0 {
            if v.multret() {
                self.k_setreturns(&v)?;
            } else if v.k != K::Void {
                self.k_exp2nextreg(&mut v)?;
            }
            self.k_set_free(base + 1);
        }
        Ok((Expr::Table(items, line), t))
    }

    pub(super) fn body(&mut self, is_method: bool, line: u32) -> Result<FuncBody, ParseError> {
        self.fs.push(FuncState::new(line, false));
        self.open_block(false);
        let mut params = Vec::new();
        if is_method {
            params.push(self.new_local(Str::from("self"), 0)?);
            self.activate(&params.clone());
        }
        self.check_next(&Tok::Char(b'('))?;
        let mut names = Vec::new();
        if self.tok.tok != Tok::Char(b')') {
            loop {
                match self.tok.tok {
                    Tok::Name(_) => {
                        let n = self.name()?;
                        names.push(self.new_local(n, names.len())?);
                    }
                    Tok::Dots => {
                        self.advance()?;
                        let a = self.new_local(Str::from("arg"), names.len())?;
                        names.push(a);
                        let fs = self.cur();
                        fs.f.is_vararg = true;
                        fs.f.needs_arg = true;
                        fs.f.arg_local = Some(a);
                        break;
                    }
                    _ => return Err(self.error("<name> or '...' expected")),
                }
                if !self.test_next(&Tok::Char(b','))? {
                    break;
                }
            }
        }
        self.activate(&names);
        let fs = self.cur();
        let arg = fs.f.arg_local;
        params.extend(names.into_iter().filter(|n| Some(*n) != arg));
        let nactvar = self.cur().active.len() as u32;
        self.k_reserve(nactvar)?;
        self.check_next(&Tok::Char(b')'))?;
        let body = self.block()?;
        let last = self.tok_end;
        self.check_match(&Tok::End, &Tok::Function, line)?;
        self.close_block();
        let mut fs = self.fs.pop().ok_or_else(|| ParseError::bare("parser state lost"))?;
        fs.f.console_frame = fs.regs.maxstack();
        fs.f.console_constants = fs.regs.constants();
        fs.f.params = params;
        fs.f.body = body;
        fs.f.last_line = last;
        Ok(fs.f)
    }
}

fn fold_unary(op: UnOp, e: Expr, line: u32) -> Expr {
    match (op, &e) {
        (UnOp::Neg, Expr::Num(n)) => Expr::Num(-n),
        _ => Expr::Un(op, Box::new(e), line),
    }
}
