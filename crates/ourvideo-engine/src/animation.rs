use crate::*;
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct EvaluatedTransform {
    pub anchor: [f64; 2],
    pub position: [f64; 2],
    pub scale: [f64; 2],
    pub rotation: f64,
    pub opacity: f64,
    /// Column-major affine matrix [a,b,c,d,tx,ty] in composition coordinates.
    pub matrix: [f64; 6],
}
fn product([a, b, c, d, x, y]: [f64; 6], [e, f, g, h, u, v]: [f64; 6]) -> [f64; 6] {
    [
        a * e + c * f,
        b * e + d * f,
        a * g + c * h,
        b * g + d * h,
        x + a * u + c * v,
        y + b * u + d * v,
    ]
}
impl EvaluatedTransform {
    pub(crate) fn inverse(self) -> Option<[f32; 8]> {
        let [a, b, c, d, x, y] = self.matrix;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-10 {
            return None;
        }
        let p = [
            19.,
            d / det,
            -b / det,
            -c / det,
            a / det,
            x,
            y,
            (self.opacity / 100.).clamp(0., 1.),
        ]
        .map(|v| v as f32);
        p.iter().all(|v| v.is_finite()).then_some(p)
    }
}
impl RenderEngine {
    pub fn eval_layer_transform(scene: &SceneIr, l: &Layer, frame: i64) -> EvaluatedTransform {
        let c = scene
            .compositions
            .values()
            .find(|c| c.layers.as_ptr_range().contains(&std::ptr::from_ref(l)))
            .or_else(|| scene.active_comp().ok());
        let ids = c.filter(|_| l.parent_id.is_some()).map(index::ids);
        let mut out = local(c, l, frame);
        let mut seen = std::collections::HashSet::new();
        let mut parent = l.parent_id.as_deref();
        while let Some(p) = parent.and_then(|id| Some(&c?.layers[*ids.as_ref()?.get(id)?])) {
            if p.id == l.id || !seen.insert(p.id.as_str()) {
                break;
            }
            out.attach(local(c, p, frame));
            parent = p.parent_id.as_deref();
        }
        out
    }
}
impl EvaluatedTransform {
    fn attach(&mut self, parent: Self) {
        self.matrix = product(parent.matrix, self.matrix);
        self.position = [self.matrix[4], self.matrix[5]];
    }
}

pub(crate) struct Transforms<'a> {
    pub comp: &'a Composition,
    pub index: &'a index::Index,
    pub frame: i64,
    cache: std::collections::HashMap<usize, EvaluatedTransform>,
}
impl<'a> Transforms<'a> {
    pub fn new(comp: &'a Composition, index: &'a index::Index, frame: i64) -> Self {
        Self {
            comp,
            index,
            frame,
            cache: Default::default(),
        }
    }
    pub fn get(&mut self, i: usize) -> EvaluatedTransform {
        let eval = |j: usize| local(Some(self.comp), &self.comp.layers[j], self.frame);
        if self.index.parents[i].is_none() {
            return eval(i);
        }
        let mut path = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut j = i;
        let mut world = loop {
            if let Some(&v) = self.cache.get(&j) {
                break v;
            }
            if !seen.insert(j) {
                // A cyclic chain has a different cutoff for every starting layer.
                let mut out = eval(i);
                for &p in &path[1..] {
                    out.attach(eval(p));
                }
                return out;
            }
            let Some(parent) = self.index.parents[j] else {
                break eval(j);
            };
            path.push(j);
            j = parent;
        };
        for child in path.into_iter().rev() {
            let mut t = eval(child);
            t.attach(world);
            self.cache.insert(child, t);
            world = t;
        }
        world
    }
}
fn local(c: Option<&Composition>, l: &Layer, frame: i64) -> EvaluatedTransform {
    let time = c.map_or(frame as f64 / 60., |c| c.fps.frame_to_seconds(frame));
    let scalar = |a: &AnimatedScalar| {
        let v = eval_scalar(a, frame as f64);
        a.expression
            .as_deref()
            .and_then(|s| eval_expression(s, time, frame, v).ok())
            .unwrap_or(v)
    };
    let vector = |a: &AnimatedVec2| {
        let mut v = eval_vec2(a, frame as f64);
        if let Some(s) = a.expression.as_deref() {
            with_program(s, |program| {
                if let Some(program) = program {
                    if let Some(y) = &program.y {
                        if let (Some(x), Some(y)) = (
                            run(&program.x, time, frame, v[0]),
                            run(y, time, frame, v[1]),
                        ) {
                            v = [x, y];
                        }
                    } else {
                        for z in &mut v {
                            *z = run(&program.x, time, frame, *z).unwrap_or(*z);
                        }
                    }
                }
            });
        }
        v
    };

    let t = &l.transform;
    let anchor = vector(&t.anchor);
    let position = vector(&t.position);
    let scale = vector(&t.scale);
    let rotation = scalar(&t.rotation);
    let opacity = scalar(&t.opacity).clamp(0., 100.);
    let (s, c) = rotation.to_radians().sin_cos();
    let [x, y] = scale.map(|z| z / 100.);
    let matrix = product(
        [c * x, s * x, -s * y, c * y, position[0], position[1]],
        [1., 0., 0., 1., -anchor[0], -anchor[1]],
    );
    EvaluatedTransform {
        anchor,
        position,
        scale,
        rotation,
        opacity,
        matrix,
    }
}

enum Op {
    Number(f64),
    Time,
    Frame,
    Value,
    Negate,
    Binary(u8),
    Call(Box<str>, usize),
}
// Postorder AST. Evaluation neither tokenizes nor allocates argument vectors.
struct Program {
    x: Vec<Op>,
    y: Option<Vec<Op>>,
}
thread_local! {
    static PROGRAMS: std::cell::RefCell<std::collections::HashMap<String,Option<Program>>>=Default::default();
}
fn with_program<T>(s: &str, f: impl FnOnce(Option<&Program>) -> T) -> T {
    if s.len() > 2048 {
        return f(None);
    }
    PROGRAMS.with_borrow_mut(|cache| {
        if let Some(p) = cache.get(s) {
            return f(p.as_ref());
        }
        if cache.len() >= 256 {
            cache.clear();
        }
        f(cache
            .entry(s.to_owned())
            .or_insert_with(|| Parser::parse(s))
            .as_ref())
    })
}
pub fn eval_expression(s: &str, time: f64, frame: i64, value: f64) -> Result<f64> {
    with_program(s, |p| {
        run(&p.filter(|v| v.y.is_none())?.x, time, frame, value)
    })
    .ok_or_else(|| err("invalid expression"))
}
fn run(code: &[Op], time: f64, frame: i64, base: f64) -> Option<f64> {
    // At most four previous arguments per nested five-argument call.
    let mut stack = [0f64; 1 + 32 * 4];
    let mut n = 0usize;
    for op in code {
        let v = match op {
            Op::Number(x) => *x,
            Op::Time => time,
            Op::Frame => frame as f64,
            Op::Value => base,
            Op::Negate => {
                n -= 1;
                -stack[n]
            }
            Op::Binary(op) => {
                n -= 2;
                let (a, b) = (stack[n], stack[n + 1]);
                match op {
                    b'+' => a + b,
                    b'-' => a - b,
                    b'*' => a * b,
                    _ => a / b,
                }
            }
            Op::Call(name, count) => {
                n -= count;
                function(time, base, name, &stack[n..n + count])?
            }
        };
        if !v.is_finite() {
            return None;
        }
        stack[n] = v;
        n += 1;
    }
    Some(stack[0])
}
struct Parser<'a> {
    rest: &'a str,
    code: Vec<Op>,
}
impl<'a> Parser<'a> {
    fn parse(s: &'a str) -> Option<Program> {
        if !s.is_ascii() {
            return None;
        }
        let mut parser = Self {
            rest: s,
            code: Vec::new(),
        };
        let vector = parser.eat(b'[');
        parser.expr(0, 0)?;
        let x = std::mem::take(&mut parser.code);
        let y = if vector {
            if !parser.eat(b',') {
                return None;
            }
            parser.expr(0, 0)?;
            if !parser.eat(b']') {
                return None;
            }
            Some(parser.code)
        } else {
            None
        };
        parser.rest.trim().is_empty().then_some(Program { x, y })
    }
    fn eat(&mut self, c: u8) -> bool {
        self.rest = self.rest.trim_start();
        if self.rest.as_bytes().first() == Some(&c) {
            self.rest = &self.rest[1..];
            true
        } else {
            false
        }
    }
    fn expr(&mut self, min: u8, depth: u8) -> Option<()> {
        if depth > 32 {
            return None;
        }
        if self.eat(b'-') {
            self.expr(3, depth + 1)?;
            self.code.push(Op::Negate);
        } else if self.eat(b'+') {
            self.expr(3, depth + 1)?;
        } else if self.eat(b'(') {
            self.expr(0, depth + 1)?;
            if !self.eat(b')') {
                return None;
            }
        } else {
            let n = self
                .rest
                .bytes()
                .take_while(|c| c.is_ascii_digit() || *c == b'.')
                .count();
            let op = if n > 0 {
                let x = self.rest[..n].parse().ok()?;
                self.rest = &self.rest[n..];
                Op::Number(x)
            } else {
                let n = self
                    .rest
                    .bytes()
                    .take_while(u8::is_ascii_alphabetic)
                    .count();
                let name = &self.rest[..n];
                self.rest = &self.rest[n..];
                match name {
                    "time" => Op::Time,
                    "frame" => Op::Frame,
                    "value" => Op::Value,
                    "pi" => Op::Number(std::f64::consts::PI),
                    _ => {
                        if n == 0 || !self.eat(b'(') {
                            return None;
                        }
                        let mut count = 0;
                        loop {
                            self.expr(0, depth + 1)?;
                            count += 1;
                            if self.eat(b')') {
                                break;
                            }
                            if count == 5 || !self.eat(b',') {
                                return None;
                            }
                        }
                        Op::Call(name.into(), count)
                    }
                }
            };
            self.code.push(op);
        }
        loop {
            self.rest = self.rest.trim_start();
            let op = self.rest.as_bytes().first().copied().unwrap_or(0);
            let prec = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.rest = &self.rest[1..];
            self.expr(prec + 1, depth + 1)?;
            self.code.push(Op::Binary(op));
        }
        Some(())
    }
}
fn function(time: f64, base: f64, name: &str, a: &[f64]) -> Option<f64> {
    let smooth = |x: f64| x * x * (3. - 2. * x);
    Some(match (name, a) {
        ("sin", [x]) => x.sin(),
        ("cos", [x]) => x.cos(),
        ("clamp", [x, l, h]) if l <= h => x.clamp(*l, *h),
        ("smoothstep", [l, h, x]) if l != h => smooth(((x - l) / (h - l)).clamp(0., 1.)),
        ("linear" | "ease", [x, l, h, a, b]) if l != h => {
            let t = ((x - l) / (h - l)).clamp(0., 1.);
            a + (b - a) * if name == "ease" { smooth(t) } else { t }
        }
        ("linear" | "ease", [x, a, b]) => {
            let t = x.clamp(0., 1.);
            a + (b - a) * if name == "ease" { smooth(t) } else { t }
        }
        ("wiggle", [freq, amp]) => {
            let x = time * freq;
            let n = x.floor();
            let t = smooth(x - n);
            let noise =
                |v: f64| ((v * 12.9898 + 78.233).sin() * 43758.5453).rem_euclid(1.) * 2. - 1.;
            base + amp * (noise(n) * (1. - t) + noise(n + 1.) * t)
        }
        _ => return None,
    })
}
