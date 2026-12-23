//! PixelMath: een formule per pixel over het beeld en andere beelden van dezelfde grootte.
//!
//! De taal is een gewone rekenuitdrukking. `T` (of `$T`) is het beeld zelf, `R`, `G` en `B`
//! zijn de kanalen ervan, andere beelden heten zoals je ze noemt. `naam[0]` kiest een kanaal;
//! zonder index rekent elk kanaal met het overeenkomstige kanaal (een monobeeld telt voor
//! alle kanalen). Bewerkingen: `+ - * / ^`, vergelijken (`< <= > >= == !=`, uitkomst 1 of
//! 0), `&&`, `||`, `!`, en `~x` voor `1 - x`. Functies: `min`, `max`, `abs`, `sqrt`, `exp`,
//! `ln`, `log` (grondtal 10), `pow`, `clamp(x[, laag, hoog])`, `iif(voorwaarde, dan,
//! anders)`, `mtf(m, x)` (middentonenfunctie), `sin`, `cos`, `floor`, `round`; over een
//! heel kanaal: `mean(T)`, `med(T)`, `sdev(T)`, `min(T)`, `max(T)`; en de plaats in het
//! beeld: `X()` en `Y()` van 0 tot 1, `r()` de afstand tot het midden (1 in de hoek).
//!
//! De formule wordt eerst ontleed tot een boom en dan in stukken van een paar duizend
//! pixels tegelijk uitgerekend, op alle kernen.

use nachtwacht_i18n::tr;

use crate::image::Image;
use crate::par;
use crate::stats;

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f32),
    Id(String),
    Op(&'static str),
    Open,
    Close,
    Comma,
    BrOpen,
    BrClose,
}

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = src.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let s = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
                i += 1;
            }
            if i < b.len() && (b[i] == 'e' || b[i] == 'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == '+' || b[j] == '-') {
                    j += 1;
                }
                if j < b.len() && b[j].is_ascii_digit() {
                    i = j;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let t: String = b[s..i].iter().collect();
            out.push(Tok::Num(
                t.parse().map_err(|_| tr!("{a} is geen getal", a = t))?,
            ));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let s = i;
            i += 1;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let t: String = b[s..i].iter().collect();
            out.push(Tok::Id(t.trim_start_matches('$').to_string()));
        } else {
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            let op = ["<=", ">=", "==", "!=", "&&", "||"]
                .into_iter()
                .find(|o| *o == two);
            if let Some(o) = op {
                out.push(Tok::Op(o));
                i += 2;
                continue;
            }
            out.push(match c {
                '+' => Tok::Op("+"),
                '-' => Tok::Op("-"),
                '*' => Tok::Op("*"),
                '/' => Tok::Op("/"),
                '^' => Tok::Op("^"),
                '<' => Tok::Op("<"),
                '>' => Tok::Op(">"),
                '!' => Tok::Op("!"),
                '~' => Tok::Op("~"),
                '(' => Tok::Open,
                ')' => Tok::Close,
                ',' => Tok::Comma,
                '[' => Tok::BrOpen,
                ']' => Tok::BrClose,
                _ => return Err(tr!("onbekend teken in de formule: {a}", a = c)),
            });
            i += 1;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stat {
    Mean,
    Med,
    Sdev,
    Min,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Func {
    Abs,
    Sqrt,
    Exp,
    Ln,
    Log,
    Pow,
    Min,
    Max,
    Clamp,
    Iif,
    Mtf,
    Sin,
    Cos,
    Floor,
    Round,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Num(f32),
    /// Beeld `img`, kanaal vast of het kanaal dat uitgerekend wordt.
    Pix(usize, Option<usize>),
    Stat(Stat, usize, Option<usize>),
    X,
    Y,
    Radius,
    Neg(Box<Node>),
    Not(Box<Node>),
    Inv(Box<Node>),
    Bin(&'static str, Box<Node>, Box<Node>),
    Call(Func, Vec<Node>),
}

struct Parser<'a> {
    t: Vec<Tok>,
    i: usize,
    names: &'a [String],
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn eat_op(&mut self, ops: &[&'static str]) -> Option<&'static str> {
        if let Some(Tok::Op(o)) = self.peek() {
            if let Some(m) = ops.iter().find(|x| *x == o) {
                self.i += 1;
                return Some(m);
            }
        }
        None
    }

    fn expect(&mut self, t: Tok, what: &str) -> Result<(), String> {
        if self.peek() == Some(&t) {
            self.i += 1;
            Ok(())
        } else {
            Err(tr!("in de formule ontbreekt {a}", a = what))
        }
    }

    /// Binaire niveaus, van zwak naar sterk bindend.
    fn level(&mut self, lv: usize) -> Result<Node, String> {
        const LEVELS: [&[&str]; 5] = [
            &["||"],
            &["&&"],
            &["<", "<=", ">", ">=", "==", "!="],
            &["+", "-"],
            &["*", "/"],
        ];
        if lv == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.level(lv + 1)?;
        while let Some(op) = self.eat_op(LEVELS[lv]) {
            let right = self.level(lv + 1)?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Node, String> {
        if self.eat_op(&["-"]).is_some() {
            return Ok(Node::Neg(Box::new(self.unary()?)));
        }
        if self.eat_op(&["+"]).is_some() {
            return self.unary();
        }
        if self.eat_op(&["!"]).is_some() {
            return Ok(Node::Not(Box::new(self.unary()?)));
        }
        if self.eat_op(&["~"]).is_some() {
            return Ok(Node::Inv(Box::new(self.unary()?)));
        }
        let base = self.atom()?;
        // machtsverheffen bindt sterker dan het minteken ervoor en van rechts naar links
        if self.eat_op(&["^"]).is_some() {
            let exp = self.unary()?;
            return Ok(Node::Bin("^", Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn image(&self, name: &str) -> Option<(usize, Option<usize>)> {
        if let Some(i) = self.names.iter().position(|n| n == name) {
            return Some((i, None));
        }
        match name {
            "T" => Some((0, None)),
            "R" => Some((0, Some(0))),
            "G" => Some((0, Some(1))),
            "B" => Some((0, Some(2))),
            _ => None,
        }
    }

    fn atom(&mut self) -> Result<Node, String> {
        match self.t.get(self.i).cloned() {
            Some(Tok::Num(v)) => {
                self.i += 1;
                Ok(Node::Num(v))
            }
            Some(Tok::Open) => {
                self.i += 1;
                let n = self.level(0)?;
                self.expect(Tok::Close, ")")?;
                Ok(n)
            }
            Some(Tok::Id(name)) => {
                self.i += 1;
                if self.peek() == Some(&Tok::Open) {
                    self.i += 1;
                    let mut args = vec![];
                    if self.peek() != Some(&Tok::Close) {
                        loop {
                            args.push(self.level(0)?);
                            if self.peek() == Some(&Tok::Comma) {
                                self.i += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(Tok::Close, ")")?;
                    return call(&name, args);
                }
                if let Some((img, mut ch)) = self.image(&name) {
                    if self.peek() == Some(&Tok::BrOpen) {
                        self.i += 1;
                        let Some(Tok::Num(k)) = self.t.get(self.i).cloned() else {
                            return Err(tr!("tussen [ ] hoort een kanaalnummer (0, 1 of 2)").into());
                        };
                        self.i += 1;
                        self.expect(Tok::BrClose, "]")?;
                        ch = Some(k as usize);
                    }
                    return Ok(Node::Pix(img, ch));
                }
                if name.eq_ignore_ascii_case("pi") {
                    return Ok(Node::Num(std::f32::consts::PI));
                }
                Err(tr!(
                    "onbekende naam in de formule: {a}. Beelden: T, R, G, B{b}",
                    a = name,
                    b = self.names[1..]
                        .iter()
                        .map(|n| format!(", {n}"))
                        .collect::<String>()
                ))
            }
            _ => Err(tr!("de formule is niet af").into()),
        }
    }
}

fn call(name: &str, args: Vec<Node>) -> Result<Node, String> {
    let lower = name.to_ascii_lowercase();
    let n = args.len();
    let wrong = |want: &str| Err(tr!("{f} verwacht {n} argument(en)", f = name, n = want));
    // statistiek over een heel kanaal: één argument dat een beeld is
    if n == 1 {
        if let Node::Pix(img, ch) = args[0] {
            let stat = match lower.as_str() {
                "mean" | "avg" => Some(Stat::Mean),
                "med" | "median" => Some(Stat::Med),
                "sdev" | "stddev" => Some(Stat::Sdev),
                "min" => Some(Stat::Min),
                "max" => Some(Stat::Max),
                _ => None,
            };
            if let Some(s) = stat {
                return Ok(Node::Stat(s, img, ch));
            }
        }
    }
    let (f, ok) = match lower.as_str() {
        "x" => return if n == 0 { Ok(Node::X) } else { wrong("0") },
        "y" => return if n == 0 { Ok(Node::Y) } else { wrong("0") },
        "r" => return if n == 0 { Ok(Node::Radius) } else { wrong("0") },
        "abs" => (Func::Abs, n == 1),
        "sqrt" => (Func::Sqrt, n == 1),
        "exp" => (Func::Exp, n == 1),
        "ln" => (Func::Ln, n == 1),
        "log" | "log10" => (Func::Log, n == 1),
        "sin" => (Func::Sin, n == 1),
        "cos" => (Func::Cos, n == 1),
        "floor" => (Func::Floor, n == 1),
        "round" => (Func::Round, n == 1),
        "pow" => (Func::Pow, n == 2),
        "mtf" => (Func::Mtf, n == 2),
        "iif" | "if" => (Func::Iif, n == 3),
        "clamp" | "clip" | "range" => (Func::Clamp, n == 1 || n == 3),
        "min" => (Func::Min, n >= 2),
        "max" => (Func::Max, n >= 2),
        "mean" | "avg" | "med" | "median" | "sdev" | "stddev" => {
            return Err(tr!(
                "{f} werkt op een heel beeld of kanaal, bijvoorbeeld {f}(T) of {f}(R)",
                f = name
            ))
        }
        _ => return Err(tr!("onbekende functie in de formule: {a}", a = name)),
    };
    if !ok {
        return wrong(match f {
            Func::Pow | Func::Mtf => "2",
            Func::Iif => "3",
            Func::Clamp => "1 of 3",
            Func::Min | Func::Max => "2 of meer",
            _ => "1",
        });
    }
    Ok(Node::Call(f, args))
}

/// Een ontlede formule.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    root: Node,
}

/// Ontleed `src`. `names[0]` is het beeld zelf (`T`); de rest zijn de namen van de andere
/// beelden, in de volgorde waarin ze aan [`Formula::eval`] worden gegeven.
pub fn parse(src: &str, names: &[String]) -> Result<Formula, String> {
    if src.trim().is_empty() {
        return Err(tr!("de formule is leeg").into());
    }
    let mut p = Parser {
        t: lex(src)?,
        i: 0,
        names,
    };
    let root = p.level(0)?;
    if p.i != p.t.len() {
        return Err(tr!("de formule loopt door na het einde (haakje te veel?)").into());
    }
    Ok(Formula { root })
}

/// Is `name` bruikbaar als naam van een beeld?
pub fn valid_name(name: &str) -> bool {
    let mut c = name.chars();
    c.next().is_some_and(|f| f.is_alphabetic() || f == '_')
        && c.all(|x| x.is_alphanumeric() || x == '_')
        && !["T", "R", "G", "B"].contains(&name)
}

fn mtf(m: f32, x: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else if x >= 1.0 {
        1.0
    } else {
        (m - 1.0) * x / ((2.0 * m - 1.0) * x - m)
    }
}

struct Ctx<'a> {
    imgs: &'a [&'a Image],
    /// Kanaal dat uitgerekend wordt.
    ch: usize,
    w: usize,
    h: usize,
}

impl Ctx<'_> {
    fn plane(&self, img: usize, ch: Option<usize>) -> Result<&[f32], String> {
        let im = self.imgs[img];
        let c = match ch {
            Some(c) if c < im.channels => c,
            Some(c) => {
                return Err(tr!(
                    "kanaal {a} bestaat niet in dat beeld (het heeft er {n})",
                    a = c,
                    n = im.channels
                ))
            }
            None => self.ch.min(im.channels - 1),
        };
        Ok(im.plane(c))
    }
}

/// Vervang statistiek door het getal (eenmalig per kanaal, niet per pixel).
fn fold(n: &Node, cx: &Ctx) -> Result<Node, String> {
    Ok(match n {
        Node::Stat(s, img, ch) => {
            let p = cx.plane(*img, *ch)?;
            Node::Num(match s {
                Stat::Mean => (p.iter().map(|v| *v as f64).sum::<f64>() / p.len() as f64) as f32,
                Stat::Med => stats::median(p),
                Stat::Sdev => {
                    let m = p.iter().map(|v| *v as f64).sum::<f64>() / p.len() as f64;
                    (p.iter().map(|v| (*v as f64 - m).powi(2)).sum::<f64>() / p.len() as f64).sqrt()
                        as f32
                }
                Stat::Min => p.iter().copied().fold(f32::INFINITY, f32::min),
                Stat::Max => p.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            })
        }
        Node::Neg(a) => Node::Neg(Box::new(fold(a, cx)?)),
        Node::Not(a) => Node::Not(Box::new(fold(a, cx)?)),
        Node::Inv(a) => Node::Inv(Box::new(fold(a, cx)?)),
        Node::Bin(o, a, b) => Node::Bin(o, Box::new(fold(a, cx)?), Box::new(fold(b, cx)?)),
        Node::Call(f, args) => Node::Call(
            *f,
            args.iter().map(|a| fold(a, cx)).collect::<Result<_, _>>()?,
        ),
        Node::Pix(img, ch) => {
            cx.plane(*img, *ch)?;
            n.clone()
        }
        other => other.clone(),
    })
}

/// Reken `n` uit voor de pixels `start..start + out.len()`.
fn eval(n: &Node, cx: &Ctx, start: usize, out: &mut [f32]) {
    let len = out.len();
    match n {
        Node::Num(v) => out.fill(*v),
        Node::Pix(img, ch) => {
            let p = cx.plane(*img, *ch).expect("gecontroleerd in fold");
            out.copy_from_slice(&p[start..start + len]);
        }
        Node::Stat(..) => unreachable!("statistiek is al vervangen"),
        Node::X => {
            for (k, o) in out.iter_mut().enumerate() {
                *o = ((start + k) % cx.w) as f32 / (cx.w.max(2) - 1) as f32;
            }
        }
        Node::Y => {
            for (k, o) in out.iter_mut().enumerate() {
                *o = ((start + k) / cx.w) as f32 / (cx.h.max(2) - 1) as f32;
            }
        }
        Node::Radius => {
            let (cxm, cym) = ((cx.w as f32 - 1.0) / 2.0, (cx.h as f32 - 1.0) / 2.0);
            let far = (cxm * cxm + cym * cym).sqrt().max(1.0);
            for (k, o) in out.iter_mut().enumerate() {
                let (x, y) = (((start + k) % cx.w) as f32, ((start + k) / cx.w) as f32);
                *o = ((x - cxm).powi(2) + (y - cym).powi(2)).sqrt() / far;
            }
        }
        Node::Neg(a) => {
            eval(a, cx, start, out);
            out.iter_mut().for_each(|v| *v = -*v);
        }
        Node::Not(a) => {
            eval(a, cx, start, out);
            out.iter_mut()
                .for_each(|v| *v = if *v == 0.0 { 1.0 } else { 0.0 });
        }
        Node::Inv(a) => {
            eval(a, cx, start, out);
            out.iter_mut().for_each(|v| *v = 1.0 - *v);
        }
        Node::Bin(op, a, b) => {
            eval(a, cx, start, out);
            let mut r = vec![0f32; len];
            eval(b, cx, start, &mut r);
            let t = |c: bool| if c { 1.0 } else { 0.0 };
            let f: fn(f32, f32) -> f32 = match *op {
                "+" => |x, y| x + y,
                "-" => |x, y| x - y,
                "*" => |x, y| x * y,
                "/" => |x, y| x / y,
                "^" => f32::powf,
                _ => |x, _| x,
            };
            for (o, r) in out.iter_mut().zip(&r) {
                *o = match *op {
                    "<" => t(*o < *r),
                    "<=" => t(*o <= *r),
                    ">" => t(*o > *r),
                    ">=" => t(*o >= *r),
                    "==" => t(*o == *r),
                    "!=" => t(*o != *r),
                    "&&" => t(*o != 0.0 && *r != 0.0),
                    "||" => t(*o != 0.0 || *r != 0.0),
                    _ => f(*o, *r),
                };
            }
        }
        Node::Call(f, args) => {
            let mut bufs: Vec<Vec<f32>> = args
                .iter()
                .skip(1)
                .map(|a| {
                    let mut b = vec![0f32; len];
                    eval(a, cx, start, &mut b);
                    b
                })
                .collect();
            eval(&args[0], cx, start, out);
            match f {
                Func::Abs => out.iter_mut().for_each(|v| *v = v.abs()),
                Func::Sqrt => out.iter_mut().for_each(|v| *v = v.max(0.0).sqrt()),
                Func::Exp => out.iter_mut().for_each(|v| *v = v.exp()),
                Func::Ln => out.iter_mut().for_each(|v| *v = v.ln()),
                Func::Log => out.iter_mut().for_each(|v| *v = v.log10()),
                Func::Sin => out.iter_mut().for_each(|v| *v = v.sin()),
                Func::Cos => out.iter_mut().for_each(|v| *v = v.cos()),
                Func::Floor => out.iter_mut().for_each(|v| *v = v.floor()),
                Func::Round => out.iter_mut().for_each(|v| *v = v.round()),
                Func::Pow => out
                    .iter_mut()
                    .zip(&bufs[0])
                    .for_each(|(v, e)| *v = v.powf(*e)),
                Func::Mtf => out
                    .iter_mut()
                    .zip(&bufs[0])
                    .for_each(|(m, x)| *m = mtf(*m, *x)),
                Func::Iif => {
                    for (k, v) in out.iter_mut().enumerate() {
                        *v = if *v != 0.0 { bufs[0][k] } else { bufs[1][k] };
                    }
                }
                Func::Clamp => {
                    if bufs.is_empty() {
                        out.iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
                    } else {
                        for (k, v) in out.iter_mut().enumerate() {
                            *v = v.max(bufs[0][k]).min(bufs[1][k]);
                        }
                    }
                }
                Func::Min => {
                    for b in bufs.drain(..) {
                        out.iter_mut().zip(&b).for_each(|(v, x)| *v = v.min(*x));
                    }
                }
                Func::Max => {
                    for b in bufs.drain(..) {
                        out.iter_mut().zip(&b).for_each(|(v, x)| *v = v.max(*x));
                    }
                }
            }
        }
    }
}

impl Formula {
    /// Eén kanaal uitrekenen. `imgs[0]` is het beeld zelf; alle beelden even groot.
    pub fn eval(&self, imgs: &[&Image], ch: usize) -> Result<Vec<f32>, String> {
        let (w, h) = (imgs[0].width, imgs[0].height);
        if let Some(bad) = imgs.iter().find(|i| (i.width, i.height) != (w, h)) {
            return Err(tr!(
                "de beelden zijn niet even groot ({a} × {b} tegen {c} × {d}); lijn ze eerst uit",
                a = bad.width,
                b = bad.height,
                c = w,
                d = h
            ));
        }
        let cx = Ctx { imgs, ch, w, h };
        let root = fold(&self.root, &cx)?;
        let mut out = vec![0f32; w * h];
        par::chunks_mut(&mut out, par::CHUNK, |start, o| {
            eval(&root, &cx, start, o);
            for v in o.iter_mut() {
                if !v.is_finite() {
                    *v = 0.0;
                }
            }
        });
        Ok(out)
    }
}

/// Wat er na het rekenen met waarden buiten 0..1 gebeurt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Range {
    /// Afkappen op 0 en 1.
    #[default]
    Afkappen,
    /// Het hele resultaat lineair naar 0..1 brengen (alle kanalen samen).
    Herschalen,
    /// Laten zoals het is (voor tussenresultaten).
    Vrij,
}

/// Voer de formules uit: één voor alle kanalen, of drie (R, G, B) voor een kleurenbeeld.
/// `sources` zijn de andere beelden met hun naam.
pub fn run(
    current: &Image,
    sources: &[(String, Image)],
    formulas: &[String],
    range: Range,
) -> Result<Image, String> {
    let mut names = vec!["T".to_string()];
    names.extend(sources.iter().map(|s| s.0.clone()));
    let mut imgs: Vec<&Image> = vec![current];
    imgs.extend(sources.iter().map(|s| &s.1));
    let channels = if formulas.len() == 3 {
        3
    } else {
        // één formule: kleur als het beeld of een van de genoemde beelden kleur is
        imgs.iter().map(|i| i.channels).max().unwrap_or(1).min(3)
    };
    let (w, h) = (current.width, current.height);
    let mut out = Image::new(w, h, channels);
    let single = (formulas.len() != 3)
        .then(|| parse(&formulas[0], &names))
        .transpose()?;
    for c in 0..channels {
        let f = match &single {
            Some(f) => f.clone(),
            None => {
                parse(&formulas[c], &names).map_err(|e| format!("{}: {e}", ["R", "G", "B"][c]))?
            }
        };
        out.plane_mut(c).copy_from_slice(&f.eval(&imgs, c)?);
    }
    match range {
        Range::Afkappen => out.clamp01(),
        Range::Herschalen => {
            let lo = out.data.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = out.data.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if hi > lo {
                let k = 1.0 / (hi - lo);
                par::for_each_mut(&mut out.data, |v| *v = (*v - lo) * k);
            } else {
                out.clamp01();
            }
        }
        Range::Vrij => {}
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(c: usize, f: impl Fn(usize, usize, usize) -> f32) -> Image {
        Image::from_fn(8, 4, c, f)
    }

    fn one(src: &str, t: &Image) -> Vec<f32> {
        parse(src, &["T".into()]).unwrap().eval(&[t], 0).unwrap()
    }

    #[test]
    fn arithmetic_and_precedence() {
        let t = img(1, |_, _, _| 0.25);
        assert_eq!(one("1 + 2 * 3", &t)[0], 7.0);
        assert_eq!(one("(1 + 2) * 3", &t)[0], 9.0);
        assert_eq!(one("-2 ^ 2", &t)[0], -4.0);
        assert_eq!(one("2 ^ 3 ^ 2", &t)[0], 512.0);
        assert_eq!(one("T * 2 + 0.1", &t)[5], 0.6);
        assert_eq!(one("~T", &t)[0], 0.75);
        assert_eq!(one("1e-1 + .5", &t)[0], 0.6);
        assert_eq!(one("T > 0.2 && T < 0.3", &t)[0], 1.0);
        assert_eq!(one("iif(T > 0.5, 1, 0.125)", &t)[0], 0.125);
        assert_eq!(one("max(T, 0.5, 0.3)", &t)[0], 0.5);
        assert_eq!(one("clamp(T * 8)", &t)[0], 1.0);
        assert!((one("mtf(0.25, 0.25)", &t)[0] - 0.5).abs() < 1e-6);
        assert!((one("sqrt($T)", &t)[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn channels_statistics_and_coordinates() {
        let t = img(3, |x, _, c| x as f32 / 7.0 * (c + 1) as f32 / 3.0);
        let names = ["T".to_string()];
        let f = parse("R + B", &names).unwrap();
        let v = f.eval(&[&t], 0).unwrap();
        assert!((v[7] - (1.0 / 3.0 + 1.0)).abs() < 1e-6);
        // zonder index: het kanaal dat uitgerekend wordt
        let v = parse("T", &names).unwrap().eval(&[&t], 1).unwrap();
        assert!((v[7] - 2.0 / 3.0).abs() < 1e-6);
        let v = parse("T[2] - med(T[2])", &names)
            .unwrap()
            .eval(&[&t], 0)
            .unwrap();
        assert!((v[0] + stats::median(t.plane(2))).abs() < 1e-6);
        let v = parse("max(B)", &names).unwrap().eval(&[&t], 0).unwrap();
        assert!((v[3] - 1.0).abs() < 1e-6);
        let v = parse("X() + Y()", &names).unwrap().eval(&[&t], 0).unwrap();
        assert_eq!(v[0], 0.0);
        assert!((v[8 * 4 - 1] - 2.0).abs() < 1e-6);
        let v = parse("r()", &names).unwrap().eval(&[&t], 0).unwrap();
        assert!((v[0] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn other_images_by_name() {
        let t = img(3, |_, _, c| 0.1 * (c + 1) as f32);
        let ha = img(1, |x, _, _| x as f32 / 10.0);
        let out = run(
            &t,
            &[("ha".into(), ha.clone())],
            &["max(T, ha)".into()],
            Range::Afkappen,
        )
        .unwrap();
        assert_eq!(out.channels, 3);
        assert!((out.plane(0)[7] - 0.7).abs() < 1e-6);
        assert!((out.plane(2)[0] - 0.3).abs() < 1e-6);
        // drie formules: Hα in rood mengen
        let out = run(
            &t,
            &[("ha".into(), ha)],
            &["R + 0.5 * ha".into(), "G".into(), "B * 2".into()],
            Range::Vrij,
        )
        .unwrap();
        assert!((out.plane(0)[4] - 0.3).abs() < 1e-6);
        assert!((out.plane(2)[4] - 0.6).abs() < 1e-6);
        let scaled = run(&t, &[], &["T * 4 - 1".into()], Range::Herschalen).unwrap();
        let (lo, hi) = scaled
            .data
            .iter()
            .fold((1.0f32, 0.0f32), |a, v| (a.0.min(*v), a.1.max(*v)));
        assert!((lo, hi) == (0.0, 1.0));
    }

    #[test]
    fn errors_say_what_is_wrong() {
        let names = ["T".to_string(), "ha".to_string()];
        for bad in [
            "",
            "T +",
            "foo(T)",
            "oiii * 2",
            "(T",
            "T)",
            "pow(T)",
            "T[5]",
            "T # 2",
            "mean(T + 1)",
        ] {
            let r = parse(bad, &names).and_then(|f| {
                let t = img(3, |_, _, _| 0.5);
                f.eval(&[&t, &t], 0)
            });
            assert!(r.is_err(), "{bad}");
        }
        let small = Image::new(4, 4, 1);
        let t = img(1, |_, _, _| 0.5);
        assert!(parse("T + ha", &names)
            .unwrap()
            .eval(&[&t, &small], 0)
            .is_err());
        assert!(
            valid_name("ha_7nm") && !valid_name("7nm") && !valid_name("T") && !valid_name("a-b")
        );
    }
}
