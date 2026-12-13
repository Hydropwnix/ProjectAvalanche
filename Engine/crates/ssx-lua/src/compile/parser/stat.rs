use super::code::{E, Ins, K};
use super::*;

fn block_follow(t: &Tok) -> bool {
    matches!(t, Tok::Else | Tok::Elseif | Tok::End | Tok::Until | Tok::Eof)
}

impl Parser<'_> {
    pub(super) fn block(&mut self) -> Result<Block, ParseError> {
        self.enter()?;
        let mut stats = Vec::new();
        while !block_follow(&self.tok.tok) {
            let last = matches!(self.tok.tok, Tok::Return | Tok::Break);
            stats.push(Stat::Line(self.tok_end));
            stats.push(self.statement()?);
            self.test_next(&Tok::Char(b';'))?;
            let n = self.cur().active.len() as u32;
            self.k_set_free(n);
            if last {
                break;
            }
        }
        self.leave();
        Ok(stats)
    }

    fn scoped_block(&mut self, is_loop: bool) -> Result<Block, ParseError> {
        self.open_block(is_loop);
        let b = self.block()?;
        self.close_block();
        Ok(b)
    }

    fn cond(&mut self) -> Result<Expr, ParseError> {
        let (x, mut e) = self.expr()?;
        if e.k == K::Nil {
            e.k = K::False;
        }
        self.k_goiftrue(&mut e)?;
        Ok(x)
    }

    fn adjust_assign(&mut self, nvars: usize, nexps: usize, e: &mut E) -> Result<(), ParseError> {
        let mut extra = nvars as i64 - nexps as i64;
        if e.multret() {
            extra = (extra + 1).max(0);
            self.k_setreturns(e)?;
            if extra > 1 {
                self.k_reserve((extra - 1) as u32)?;
            }
        } else {
            if e.k != K::Void {
                self.k_exp2nextreg(e)?;
            }
            if extra > 0 {
                self.k_reserve(extra as u32)?;
            }
        }
        Ok(())
    }

    fn statement(&mut self) -> Result<Stat, ParseError> {
        let line = self.tok_end;
        match self.tok.tok {
            Tok::If => self.if_stat(line),
            Tok::While => {
                self.advance()?;
                let cond = self.cond()?;
                self.check_next(&Tok::Do)?;
                let body = self.scoped_block(true)?;
                self.check_match(&Tok::End, &Tok::While, line)?;
                Ok(Stat::While(cond, body))
            }
            Tok::Do => {
                self.advance()?;
                let b = self.scoped_block(false)?;
                self.check_match(&Tok::End, &Tok::Do, line)?;
                Ok(Stat::Do(b))
            }
            Tok::For => self.for_stat(line),
            Tok::Repeat => {
                self.advance()?;
                self.open_block(true);
                let body = self.block()?;
                self.check_match(&Tok::Until, &Tok::Repeat, line)?;
                let cond = self.cond()?;
                self.close_block();
                Ok(Stat::Repeat(body, cond))
            }
            Tok::Function => {
                self.advance()?;
                let n = self.name()?;
                let (base, mut v) = self.single_var_e(n)?;
                let mut sufs = Vec::new();
                let mut is_method = false;
                while self.tok.tok == Tok::Char(b'.') || self.tok.tok == Tok::Char(b':') {
                    is_method = self.tok.tok == Tok::Char(b':');
                    self.k_exp2anyreg(&mut v)?;
                    self.advance()?;
                    let tline = self.tok_end;
                    let (k, mut ke) = self.name_const()?;
                    self.k_indexed(&mut v, &mut ke)?;
                    sufs.push(Suffix::Index(Expr::Str(k), tline));
                    if is_method {
                        break;
                    }
                }
                let target = if sufs.is_empty() { base } else { Expr::Suffixed(Box::new(base), sufs) };
                let f = self.body(is_method, line)?;
                self.k_storevar(&v, &mut E::new(K::Reloc(Ins::Other)))?;
                Ok(Stat::Assign(vec![self.to_lvalue(target)?], vec![Expr::Func(Box::new(f))]))
            }
            Tok::Local => {
                self.advance()?;
                if self.test_next(&Tok::Function)? {
                    let n = self.name()?;
                    let id = self.new_local(n, 0)?;
                    let v = E::new(K::Local(self.cur().regs.freereg));
                    self.k_reserve(1)?;
                    self.activate(&[id]);
                    let f = self.body(false, line)?;
                    self.k_storevar(&v, &mut E::new(K::Reloc(Ins::Other)))?;
                    Ok(Stat::LocalFunction(id, Box::new(f)))
                } else {
                    let mut names = Vec::new();
                    loop {
                        let n = self.name()?;
                        names.push(self.new_local(n, names.len())?);
                        if !self.test_next(&Tok::Char(b','))? {
                            break;
                        }
                    }
                    let (exprs, mut e) = if self.test_next(&Tok::Char(b'='))? {
                        self.exprlist()?
                    } else {
                        (Vec::new(), E::new(K::Void))
                    };
                    self.adjust_assign(names.len(), exprs.len(), &mut e)?;
                    self.activate(&names);
                    Ok(Stat::Local(names, exprs))
                }
            }
            Tok::Return => {
                self.advance()?;
                let exprs = if block_follow(&self.tok.tok) || self.tok.tok == Tok::Char(b';') {
                    Vec::new()
                } else {
                    let (exprs, mut e) = self.exprlist()?;
                    if e.multret() {
                        self.k_setreturns(&e)?;
                    } else if exprs.len() == 1 {
                        self.k_exp2anyreg(&mut e)?;
                    } else {
                        self.k_exp2nextreg(&mut e)?;
                    }
                    exprs
                };
                Ok(Stat::Return(exprs, line))
            }
            Tok::Break => {
                self.advance()?;
                if !self.cur().blocks.iter().any(|b| b.is_loop) {
                    return Err(self.error("no loop to break"));
                }
                Ok(Stat::Break(line))
            }
            _ => self.expr_stat(),
        }
    }

    fn if_stat(&mut self, line: u32) -> Result<Stat, ParseError> {
        let mut conds = Vec::new();
        self.advance()?;
        let c = self.cond()?;
        self.check_next(&Tok::Then)?;
        conds.push((c, self.scoped_block(false)?));
        let mut els = None;
        loop {
            match self.tok.tok {
                Tok::Elseif => {
                    self.advance()?;
                    let c = self.cond()?;
                    self.check_next(&Tok::Then)?;
                    conds.push((c, self.scoped_block(false)?));
                }
                Tok::Else => {
                    self.advance()?;
                    els = Some(self.scoped_block(false)?);
                    self.check_match(&Tok::End, &Tok::If, line)?;
                    break;
                }
                _ => {
                    self.check_match(&Tok::End, &Tok::If, line)?;
                    break;
                }
            }
        }
        Ok(Stat::If(conds, els))
    }

    fn for_hidden(&mut self, names: [&str; 3]) -> Result<Vec<LocalId>, ParseError> {
        names.iter().enumerate().map(|(i, s)| self.new_local(Str::from(*s), i)).collect()
    }

    fn for_stat(&mut self, line: u32) -> Result<Stat, ParseError> {
        self.advance()?;
        self.open_block(true);
        let n1 = self.name()?;
        let base = self.cur().active.len() as u16;
        let st = match self.tok.tok {
            Tok::Char(b'=') => {
                let hidden = self.for_hidden(["(for index)", "(for limit)", "(for step)"])?;
                let var = self.new_local(n1, 3)?;
                self.advance()?;
                let (start, mut e) = self.expr()?;
                self.k_exp2nextreg(&mut e)?;
                self.check_next(&Tok::Char(b','))?;
                let (limit, mut e) = self.expr()?;
                self.k_exp2nextreg(&mut e)?;
                let step = if self.test_next(&Tok::Char(b','))? {
                    let (s, mut e) = self.expr()?;
                    self.k_exp2nextreg(&mut e)?;
                    Some(s)
                } else {
                    self.k_number(1.0)?;
                    self.k_reserve(1)?;
                    None
                };
                let body = self.for_body(&hidden, &[var])?;
                Stat::NumFor { base, var, start, limit, step, body, line }
            }
            Tok::Char(b',') | Tok::In => {
                let hidden = self.for_hidden(["(for generator)", "(for state)", "(for control)"])?;
                let mut vars = vec![self.new_local(n1, 3)?];
                while self.test_next(&Tok::Char(b','))? {
                    let n = self.name()?;
                    vars.push(self.new_local(n, 3 + vars.len())?);
                }
                self.check_next(&Tok::In)?;
                let (exprs, mut e) = self.exprlist()?;
                self.adjust_assign(3, exprs.len(), &mut e)?;
                self.k_checkstack(3)?;
                let body = self.for_body(&hidden, &vars)?;
                Stat::GenFor { base, vars, exprs, body, line }
            }
            _ => return Err(self.error("'=' or 'in' expected")),
        };
        self.check_match(&Tok::End, &Tok::For, line)?;
        self.close_block();
        Ok(st)
    }

    fn for_body(&mut self, hidden: &[LocalId], vars: &[LocalId]) -> Result<Block, ParseError> {
        self.activate(hidden);
        self.check_next(&Tok::Do)?;
        self.open_block(false);
        self.activate(vars);
        self.k_reserve(vars.len() as u32)?;
        let body = self.block()?;
        self.close_block();
        Ok(body)
    }

    fn to_lvalue(&self, e: Expr) -> Result<LValue, ParseError> {
        Ok(match e {
            Expr::Local(id) => LValue::Local(id),
            Expr::Upval(i) => LValue::Upval(i),
            Expr::Global(n) => LValue::Global(n),
            Expr::Suffixed(base, mut sufs) => match sufs.pop() {
                Some(Suffix::Index(k, l)) => {
                    let o = if sufs.is_empty() { base } else { Box::new(Expr::Suffixed(base, sufs)) };
                    LValue::Index(o, Box::new(k), l)
                }
                _ => return Err(self.error("syntax error")),
            },
            _ => return Err(self.error("syntax error")),
        })
    }

    fn check_target(&self, v: &E) -> Result<(), ParseError> {
        if matches!(v.k, K::Local(_) | K::Upval | K::Global | K::Indexed(..)) {
            Ok(())
        } else {
            Err(self.error("syntax error"))
        }
    }

    fn check_conflict(&mut self, targets: &mut [E], reg: u32) -> Result<(), ParseError> {
        let extra = self.cur().regs.freereg;
        let mut conflict = false;
        for t in targets.iter_mut() {
            if let K::Indexed(tab, key) = &mut t.k {
                if *tab == reg {
                    conflict = true;
                    *tab = extra;
                }
                if *key == reg {
                    conflict = true;
                    *key = extra;
                }
            }
        }
        if conflict {
            self.k_reserve(1)?;
        }
        Ok(())
    }

    fn expr_stat(&mut self) -> Result<Stat, ParseError> {
        let (x, v) = self.primary_expr()?;
        if matches!(v.k, K::Call(_)) {
            return Ok(Stat::Call(x));
        }
        self.check_target(&v)?;
        let mut xs = vec![x];
        let mut targets = vec![v];
        while self.test_next(&Tok::Char(b','))? {
            let (x, v) = self.primary_expr()?;
            if let K::Local(reg) = v.k {
                self.check_conflict(&mut targets, reg)?;
            }
            let left = MAXCCALLS.saturating_sub(self.depth);
            if targets.len() > left as usize {
                return Err(self.limit_error(left as usize, "variables in assignment"));
            }
            self.check_target(&v)?;
            xs.push(x);
            targets.push(v);
        }
        self.check_next(&Tok::Char(b'='))?;
        let (exprs, mut e) = self.exprlist()?;
        let (nvars, nexps) = (targets.len(), exprs.len());
        let mut rest = targets.len();
        if nexps == nvars {
            self.k_setoneret(&mut e);
            rest -= 1;
            self.k_storevar(&targets[rest], &mut e)?;
        } else {
            self.adjust_assign(nvars, nexps, &mut e)?;
            if nexps > nvars {
                let r = self.cur().regs.freereg;
                self.k_set_free(r.saturating_sub((nexps - nvars) as u32));
            }
        }
        while rest > 0 {
            rest -= 1;
            let top = self.cur().regs.freereg.saturating_sub(1);
            self.k_storevar(&targets[rest], &mut E::new(K::NonReloc(top)))?;
        }
        let targets = xs.into_iter().map(|x| self.to_lvalue(x)).collect::<Result<_, _>>()?;
        Ok(Stat::Assign(targets, exprs))
    }
}
