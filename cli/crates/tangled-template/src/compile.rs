use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::rc::Rc;

use jj_dsl::dsl_util::AliasExpandError as _;
use jj_dsl::template_parser::{
    self as tp, BinaryOp, ExpressionKind, ExpressionNode, FunctionCallNode, TemplateParseError,
    TemplateParseErrorKind, UnaryOp,
};

use crate::types::{Schema, Type};
use crate::value::{CommitId, Object, ShortestIdPrefix, Styled, Value, pad};

pub type Usage = BTreeSet<(String, String)>;

pub struct Env<'v> {
    this: &'v Value,
    locals: Vec<Value>,
}

type Eval = Rc<dyn Fn(&mut Env<'_>) -> Value>;
type StyledEval = Rc<dyn Fn(&mut Env<'_>) -> Styled>;
type BoolEval = Rc<dyn Fn(&mut Env<'_>) -> bool>;
type StyleFn = Rc<dyn Fn(&Value) -> Styled>;
type TextEval = Rc<dyn Fn(&mut Env<'_>) -> String>;

#[derive(Clone)]
struct Compiled {
    ty: Type,
    eval: Eval,
    constant: Option<Value>,
    label: Option<Rc<str>>,
}

impl Compiled {
    fn new(ty: Type, eval: impl Fn(&mut Env<'_>) -> Value + 'static) -> Self {
        Self {
            ty,
            eval: Rc::new(eval),
            constant: None,
            label: None,
        }
    }

    fn constant(value: Value) -> Self {
        let ty = type_of(&value);
        let kept = value.clone();
        Self {
            ty,
            eval: Rc::new(move |_| kept.clone()),
            constant: Some(value),
            label: None,
        }
    }
}

fn type_of(value: &Value) -> Type {
    match value {
        Value::String(_) => Type::String,
        Value::Integer(_) => Type::Integer,
        Value::Boolean(_) => Type::Boolean,
        Value::Timestamp(_) => Type::Timestamp,
        Value::CommitId(_) => Type::CommitId,
        Value::ShortestIdPrefix(_) => Type::ShortestIdPrefix,
        Value::Template(_) => Type::Template,
        Value::List(items) => Type::list(items.first().map_or(Type::String, type_of)),
        Value::Object(object) => Type::object(&object.ty),
    }
}

fn default_value(ty: &Type) -> Value {
    match ty {
        Type::String => Value::String(String::new()),
        Type::Integer => Value::Integer(0),
        Type::Boolean => Value::Boolean(false),
        Type::Timestamp => Value::Timestamp(jiff::Timestamp::UNIX_EPOCH),
        Type::CommitId => Value::CommitId(CommitId::new("", 0)),
        Type::ShortestIdPrefix => Value::ShortestIdPrefix(ShortestIdPrefix::default()),
        Type::Template => Value::Template(Styled::new()),
        Type::List(_) => Value::list([]),
        Type::Object(name) => Value::from(Object::new(name.as_ref(), "")),
    }
}

#[derive(Clone, Debug)]
pub struct Source {
    pub text: String,
    pub origin: String,
}

impl Source {
    pub fn new(text: impl Into<String>, origin: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            origin: origin.into(),
        }
    }
}

#[derive(Debug)]
pub struct Error {
    pub origin: String,
    pub error: TemplateParseError,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid template in {}", self.origin)?;
        let mut current = Some(&self.error);
        let mut hint = None;
        while let Some(error) = current {
            write!(f, "\n{error}")?;
            if let TemplateParseErrorKind::NoSuchKeyword { candidates, .. }
            | TemplateParseErrorKind::NoSuchFunction { candidates, .. }
            | TemplateParseErrorKind::NoSuchMethod { candidates, .. } = error.kind()
                && !candidates.is_empty()
            {
                hint = Some(candidates.clone());
            }
            current = error.origin();
        }
        if let Some(candidates) = hint {
            let names: Vec<String> = candidates.iter().map(|name| format!("`{name}`")).collect();
            write!(f, "\nhint: did you mean {}?", names.join(", "))?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

enum Fail {
    Here(TemplateParseError),
    Elsewhere(Error),
}

impl From<TemplateParseError> for Fail {
    fn from(error: TemplateParseError) -> Self {
        Self::Here(error)
    }
}

impl From<jj_dsl::dsl_util::InvalidArguments<'_>> for Fail {
    fn from(error: jj_dsl::dsl_util::InvalidArguments<'_>) -> Self {
        Self::Here(error.into())
    }
}

type Result<T, E = Fail> = std::result::Result<T, E>;

struct Display {
    eval: StyledEval,
    used: Usage,
}

pub struct Engine {
    schema: Schema,
    aliases: tp::TemplateAliasesMap,
    displays: BTreeMap<String, Source>,
    constants: BTreeMap<String, Value>,
    cache: RefCell<HashMap<String, Rc<Display>>>,
    building: RefCell<BTreeSet<String>>,
}

pub struct Template {
    eval: StyledEval,
    used: Usage,
}

impl Template {
    pub fn render(&self, this: &Value) -> Styled {
        let mut env = Env {
            this,
            locals: Vec::new(),
        };
        (self.eval)(&mut env)
    }

    pub fn uses(&self, ty: &str, field: &str) -> bool {
        self.used.contains(&(ty.to_owned(), field.to_owned()))
    }

    pub fn used(&self) -> &Usage {
        &self.used
    }
}

impl Engine {
    pub fn new(schema: Schema) -> Self {
        Self {
            schema,
            aliases: tp::TemplateAliasesMap::new(),
            displays: BTreeMap::new(),
            constants: BTreeMap::new(),
            cache: RefCell::new(HashMap::new()),
            building: RefCell::new(BTreeSet::new()),
        }
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    pub fn alias(&mut self, declaration: &str, definition: &str) -> Result<(), Error> {
        self.aliases
            .insert(declaration, definition, None)
            .map_err(|error| Error {
                origin: format!("template-aliases.'{declaration}'"),
                error,
            })
    }

    pub fn display(&mut self, key: impl Into<String>, source: Source) {
        self.displays.insert(key.into(), source);
        self.cache.borrow_mut().clear();
    }

    pub fn constant(&mut self, name: impl Into<String>, value: impl Into<Value>) {
        self.constants.insert(name.into(), value.into());
        self.cache.borrow_mut().clear();
    }

    pub fn compile(&self, source: &Source, this: Option<&str>) -> Result<Template, Error> {
        let this = this.map(Type::object);
        self.compile_typed(source, this)
    }

    fn compile_typed(&self, source: &Source, this: Option<Type>) -> Result<Template, Error> {
        let wrap = |fail: Fail| match fail {
            Fail::Here(error) => Error {
                origin: source.origin.clone(),
                error: error.extend_alias_candidates(&self.aliases),
            },
            Fail::Elsewhere(error) => error,
        };
        let node = tp::parse(&source.text, &self.aliases).map_err(|error| wrap(error.into()))?;
        let mut ctx = Ctx {
            engine: self,
            this,
            locals: Vec::new(),
            live: true,
            used: Usage::new(),
        };
        let compiled = ctx.expr(&node).map_err(wrap)?;
        let eval = ctx.template(compiled).map_err(wrap)?;
        Ok(Template {
            eval,
            used: ctx.used,
        })
    }

    fn display_for(&self, key: &str, this: &Type) -> Result<Option<Rc<Display>>> {
        if self.building.borrow().contains(key) {
            return Ok(None);
        }
        if let Some(found) = self.cache.borrow().get(key) {
            return Ok(Some(Rc::clone(found)));
        }
        let Some(source) = self.displays.get(key) else {
            return Ok(None);
        };
        self.building.borrow_mut().insert(key.to_owned());
        let result = self.compile_typed(source, Some(this.clone()));
        self.building.borrow_mut().remove(key);
        let template = result.map_err(Fail::Elsewhere)?;
        let display = Rc::new(Display {
            eval: template.eval,
            used: template.used,
        });
        self.cache
            .borrow_mut()
            .insert(key.to_owned(), Rc::clone(&display));
        Ok(Some(display))
    }
}

struct Ctx<'e> {
    engine: &'e Engine,
    this: Option<Type>,
    locals: Vec<(String, Type)>,
    live: bool,
    used: Usage,
}

fn expression_error(message: impl Into<String>, span: pest::Span<'_>) -> Fail {
    Fail::Here(TemplateParseError::expression(message, span))
}

fn expected(expected: &str, actual: &Type, span: pest::Span<'_>) -> Fail {
    Fail::Here(TemplateParseError::expected_type(
        expected,
        &actual.to_string(),
        span,
    ))
}

const FUNCTION_NAMES: &[&str] = &[
    "if",
    "concat",
    "separate",
    "join",
    "surround",
    "coalesce",
    "label",
    "color",
    "background",
    "hyperlink",
    "row",
    "pad_start",
    "pad_end",
    "pad_centered",
    "truncate_start",
    "truncate_end",
    "indent",
    "stringify",
    "json",
];

const STRING_METHODS: &[&str] = &[
    "len",
    "contains",
    "starts_with",
    "ends_with",
    "first_line",
    "lines",
    "upper",
    "lower",
    "trim",
    "substr",
    "replace",
];
const TIMESTAMP_METHODS: &[&str] = &["ago", "date", "format", "unix"];
const COMMIT_ID_METHODS: &[&str] = &["normal_hex", "short", "shortest"];
const SHORTEST_ID_METHODS: &[&str] = &["prefix", "rest", "upper", "lower"];
const SHORT_LEN: i64 = 12;
const LIST_METHODS: &[&str] = &[
    "len", "map", "filter", "any", "all", "join", "take", "skip", "first",
];

impl Ctx<'_> {
    fn dead<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let live = std::mem::replace(&mut self.live, false);
        let out = f(self);
        self.live = live;
        out
    }

    fn expr(&mut self, node: &ExpressionNode<'_>) -> Result<Compiled> {
        match &node.kind {
            ExpressionKind::Identifier(name) => self.identifier(name, node.span),
            ExpressionKind::Boolean(value) => Ok(Compiled::constant(Value::Boolean(*value))),
            ExpressionKind::Integer(value) => Ok(Compiled::constant(Value::Integer(*value))),
            ExpressionKind::String(text) => Ok(Compiled::constant(Value::String(text.clone()))),
            ExpressionKind::Pattern(_) => Err(expression_error(
                "String patterns may only be passed to methods such as `contains()`",
                node.span,
            )),
            ExpressionKind::Unary(op, inner) => self.unary(*op, inner, node.span),
            ExpressionKind::Binary(op, lhs, rhs) => self.binary(*op, lhs, rhs, node.span),
            ExpressionKind::Concat(items) => {
                let parts = items
                    .iter()
                    .map(|item| {
                        let compiled = self.expr(item)?;
                        self.template(compiled)
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Compiled::new(Type::Template, move |env| {
                    let mut out = Styled::new();
                    for part in &parts {
                        out.push(part(env));
                    }
                    Value::Template(out)
                }))
            }
            ExpressionKind::FunctionCall(function) => self.function(function),
            ExpressionKind::MethodCall(call) => {
                let object = self.expr(&call.object)?;
                self.method(object, &call.function)
            }
            ExpressionKind::Lambda(_) => Err(expression_error(
                "Lambdas may only be passed to methods such as `map()`",
                node.span,
            )),
            ExpressionKind::Map(_) => Err(expression_error(
                "Map literals are not supported",
                node.span,
            )),
            ExpressionKind::AliasExpanded(id, inner) => {
                self.expr(inner).map_err(|fail| match fail {
                    Fail::Here(error) => Fail::Here(error.within_alias_expansion(*id, node.span)),
                    other => other,
                })
            }
        }
    }

    fn keyword_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.locals.iter().map(|(name, _)| name.clone()).collect();
        names.extend(self.engine.constants.keys().cloned());
        if let Some(Type::Object(name)) = &self.this
            && let Some(object) = self.engine.schema.get(name)
        {
            names.extend(object.fields.keys().cloned());
        }
        if self.this.is_some() {
            names.push("self".to_owned());
        }
        names
    }

    fn identifier(&mut self, name: &str, span: pest::Span<'_>) -> Result<Compiled> {
        if let Some(index) = self.locals.iter().rposition(|(local, _)| local == name) {
            let ty = self.locals[index].1.clone();
            return Ok(Compiled::new(ty, move |env| env.locals[index].clone()));
        }
        if name == "self"
            && let Some(ty) = self.this.clone()
        {
            return Ok(Compiled::new(ty, |env| env.this.clone()));
        }
        if let Some(value) = self.engine.constants.get(name) {
            return Ok(Compiled::constant(value.clone()));
        }
        if let Some(ty) = self.this.clone() {
            let this = Compiled::new(ty, |env| env.this.clone());
            let call = FunctionCallNode {
                name,
                name_span: span,
                args: Vec::new(),
                keyword_args: Vec::new(),
                args_span: span,
            };
            match self.method(this, &call) {
                Err(Fail::Here(error))
                    if matches!(error.kind(), TemplateParseErrorKind::NoSuchMethod { .. }) => {}
                other => return other,
            }
        }
        let candidates = jj_dsl::dsl_util::collect_similar(name, self.keyword_names());
        Err(Fail::Here(TemplateParseError::with_span(
            TemplateParseErrorKind::NoSuchKeyword {
                name: name.to_owned(),
                candidates,
            },
            span,
        )))
    }

    fn template(&mut self, compiled: Compiled) -> Result<StyledEval> {
        let style = self.style_fn(&compiled.ty)?;
        let labels: Vec<Rc<str>> = compiled.label.into_iter().collect();
        let eval = compiled.eval;
        Ok(Rc::new(move |env| style(&eval(env)).labelled(&labels)))
    }

    fn style_fn(&mut self, ty: &Type) -> Result<StyleFn> {
        match ty {
            Type::Template => Ok(Rc::new(|value| value.clone().into_styled())),
            Type::String | Type::Integer | Type::Boolean => {
                Ok(Rc::new(|value| Styled::text(value.plain())))
            }
            Type::CommitId => {
                let label: [Rc<str>; 1] = [Rc::from("commit_id")];
                Ok(Rc::new(move |value| {
                    Styled::text(value.plain()).labelled(&label)
                }))
            }
            Type::ShortestIdPrefix => {
                let prefix: [Rc<str>; 1] = [Rc::from("prefix")];
                let rest: [Rc<str>; 1] = [Rc::from("rest")];
                Ok(Rc::new(move |value| {
                    let Value::ShortestIdPrefix(id) = value else {
                        return Styled::text(value.plain());
                    };
                    let mut out = Styled::text(id.prefix.clone()).labelled(&prefix);
                    out.push(Styled::text(id.rest.clone()).labelled(&rest));
                    out
                }))
            }
            Type::List(item) => {
                let inner = self.style_fn(item)?;
                Ok(Rc::new(move |value| {
                    let mut out = Styled::new();
                    for (index, item) in value.as_list().iter().enumerate() {
                        if index > 0 {
                            out.push_str(" ");
                        }
                        out.push(inner(item));
                    }
                    out
                }))
            }
            Type::Timestamp | Type::Object(_) => {
                let label = self
                    .engine
                    .schema
                    .type_label(ty)
                    .unwrap_or_else(|| ty.to_string());
                let with_text = matches!(ty, Type::Object(name)
                    if self.engine.schema.get(name).is_some_and(|object| object.label_with_text));
                let display = match self.engine.schema.display_key(ty) {
                    Some(key) => self.engine.display_for(key, ty)?,
                    None => None,
                };
                if self.live
                    && let Some(display) = &display
                {
                    self.used.extend(display.used.iter().cloned());
                }
                let label: Rc<str> = Rc::from(label.as_str());
                Ok(Rc::new(move |value| {
                    let mut labels = vec![Rc::clone(&label)];
                    if with_text {
                        labels.push(Rc::from(value.as_str()));
                    }
                    let styled = match (&display, value) {
                        (Some(display), _) => {
                            let mut env = Env {
                                this: value,
                                locals: Vec::new(),
                            };
                            (display.eval)(&mut env)
                        }
                        (None, Value::Timestamp(at)) => Styled::text(ago(*at)),
                        (None, other) => Styled::text(other.as_str()),
                    };
                    styled.labelled(&labels)
                }))
            }
        }
    }

    fn boolean(&mut self, compiled: &Compiled, span: pest::Span<'_>) -> Result<BoolEval> {
        match compiled.ty {
            Type::Integer | Type::Timestamp => Err(expected("Boolean", &compiled.ty, span)),
            _ => {
                let eval = Rc::clone(&compiled.eval);
                Ok(Rc::new(move |env| eval(env).as_bool()))
            }
        }
    }

    fn integer(&mut self, node: &ExpressionNode<'_>) -> Result<Eval> {
        let compiled = self.expr(node)?;
        if compiled.ty != Type::Integer {
            return Err(expected("Integer", &compiled.ty, node.span));
        }
        Ok(compiled.eval)
    }

    fn text(&mut self, node: &ExpressionNode<'_>) -> Result<TextEval> {
        let compiled = self.expr(node)?;
        match compiled.ty {
            Type::String => {
                let eval = compiled.eval;
                Ok(Rc::new(move |env| eval(env).as_str().to_owned()))
            }
            _ => {
                let styled = self.template(compiled)?;
                Ok(Rc::new(move |env| styled(env).plain()))
            }
        }
    }

    fn styled(&mut self, node: &ExpressionNode<'_>) -> Result<StyledEval> {
        let compiled = self.expr(node)?;
        self.template(compiled)
    }

    fn unary(
        &mut self,
        op: UnaryOp,
        inner: &ExpressionNode<'_>,
        span: pest::Span<'_>,
    ) -> Result<Compiled> {
        let compiled = self.expr(inner)?;
        match op {
            UnaryOp::LogicalNot => {
                if let Some(value) = &compiled.constant {
                    return Ok(Compiled::constant(Value::Boolean(!value.as_bool())));
                }
                let test = self.boolean(&compiled, inner.span)?;
                Ok(Compiled::new(Type::Boolean, move |env| {
                    Value::Boolean(!test(env))
                }))
            }
            UnaryOp::Negate => {
                if compiled.ty != Type::Integer {
                    return Err(expected("Integer", &compiled.ty, span));
                }
                let eval = compiled.eval;
                Ok(Compiled::new(Type::Integer, move |env| {
                    Value::Integer(eval(env).as_int().saturating_neg())
                }))
            }
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        lhs: &ExpressionNode<'_>,
        rhs: &ExpressionNode<'_>,
        span: pest::Span<'_>,
    ) -> Result<Compiled> {
        if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
            let and = op == BinaryOp::LogicalAnd;
            let left = self.expr(lhs)?;
            let left_test = self.boolean(&left, lhs.span)?;
            if let Some(value) = &left.constant {
                let decided = value.as_bool();
                if decided != and {
                    self.dead(|ctx| {
                        let right = ctx.expr(rhs)?;
                        ctx.boolean(&right, rhs.span)
                    })?;
                    return Ok(Compiled::constant(Value::Boolean(decided)));
                }
                let right = self.expr(rhs)?;
                let right_test = self.boolean(&right, rhs.span)?;
                return Ok(Compiled::new(Type::Boolean, move |env| {
                    Value::Boolean(right_test(env))
                }));
            }
            let right = self.expr(rhs)?;
            let right_test = self.boolean(&right, rhs.span)?;
            return Ok(Compiled::new(Type::Boolean, move |env| {
                let left = left_test(env);
                Value::Boolean(if and {
                    left && right_test(env)
                } else {
                    left || right_test(env)
                })
            }));
        }
        let left = self.expr(lhs)?;
        let right = self.expr(rhs)?;
        let (l, r) = (Rc::clone(&left.eval), Rc::clone(&right.eval));
        match op {
            BinaryOp::Eq | BinaryOp::Ne => {
                let negate = op == BinaryOp::Ne;
                let comparable = matches!(
                    (&left.ty, &right.ty),
                    (
                        Type::String | Type::Object(_) | Type::CommitId,
                        Type::String | Type::Object(_) | Type::CommitId
                    ) | (Type::Integer, Type::Integer)
                        | (Type::Boolean, Type::Boolean)
                        | (Type::Timestamp, Type::Timestamp)
                );
                if !comparable {
                    return Err(expression_error(
                        format!(
                            "Cannot compare expressions of type `{}` and `{}`",
                            left.ty, right.ty
                        ),
                        span,
                    ));
                }
                Ok(Compiled::new(Type::Boolean, move |env| {
                    let (a, b) = (l(env), r(env));
                    let same = match (&a, &b) {
                        (Value::Integer(x), Value::Integer(y)) => x == y,
                        (Value::Boolean(x), Value::Boolean(y)) => x == y,
                        (Value::Timestamp(x), Value::Timestamp(y)) => x == y,
                        _ => a.as_str() == b.as_str(),
                    };
                    Value::Boolean(same != negate)
                }))
            }
            BinaryOp::Ge | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Lt => {
                let ordered = matches!(
                    (&left.ty, &right.ty),
                    (Type::Integer, Type::Integer) | (Type::Timestamp, Type::Timestamp)
                );
                if !ordered {
                    return Err(expression_error(
                        format!(
                            "Cannot compare expressions of type `{}` and `{}`",
                            left.ty, right.ty
                        ),
                        span,
                    ));
                }
                Ok(Compiled::new(Type::Boolean, move |env| {
                    let ordering = match (l(env), r(env)) {
                        (Value::Timestamp(a), Value::Timestamp(b)) => a.cmp(&b),
                        (a, b) => a.as_int().cmp(&b.as_int()),
                    };
                    Value::Boolean(match op {
                        BinaryOp::Ge => ordering.is_ge(),
                        BinaryOp::Gt => ordering.is_gt(),
                        BinaryOp::Le => ordering.is_le(),
                        _ => ordering.is_lt(),
                    })
                }))
            }
            _ => {
                for (compiled, node) in [(&left, lhs), (&right, rhs)] {
                    if compiled.ty != Type::Integer {
                        return Err(expected("Integer", &compiled.ty, node.span));
                    }
                }
                Ok(Compiled::new(Type::Integer, move |env| {
                    let (a, b) = (l(env).as_int(), r(env).as_int());
                    Value::Integer(match op {
                        BinaryOp::Add => a.saturating_add(b),
                        BinaryOp::Sub => a.saturating_sub(b),
                        BinaryOp::Mul => a.saturating_mul(b),
                        BinaryOp::Div => a.checked_div(b).unwrap_or(0),
                        _ => a.checked_rem(b).unwrap_or(0),
                    })
                }))
            }
        }
    }

    fn branch(&mut self, node: &ExpressionNode<'_>, live: bool) -> Result<Compiled> {
        if live {
            self.expr(node)
        } else {
            self.dead(|ctx| ctx.expr(node))
        }
    }

    fn many(&mut self, nodes: &[ExpressionNode<'_>]) -> Result<Vec<StyledEval>> {
        nodes.iter().map(|node| self.styled(node)).collect()
    }

    fn function(&mut self, function: &FunctionCallNode<'_>) -> Result<Compiled> {
        let template = |eval: Box<dyn Fn(&mut Env<'_>) -> Styled>| {
            Compiled::new(Type::Template, move |env| Value::Template(eval(env)))
        };
        match function.name {
            "if" => {
                let ([condition, then], [otherwise]) = function.expect_arguments()?;
                let test_compiled = self.expr(condition)?;
                let test = self.boolean(&test_compiled, condition.span)?;
                let decided = test_compiled.constant.as_ref().map(Value::as_bool);
                let then = self.branch(then, decided != Some(false))?;
                let otherwise = match otherwise {
                    Some(node) => Some(self.branch(node, decided != Some(true))?),
                    None => None,
                };
                if let Some(otherwise) = &otherwise
                    && otherwise.ty == then.ty
                    && then.ty != Type::Template
                {
                    let ty = then.ty.clone();
                    let (a, b) = (then.eval, Rc::clone(&otherwise.eval));
                    return Ok(Compiled::new(
                        ty,
                        move |env| {
                            if test(env) { a(env) } else { b(env) }
                        },
                    ));
                }
                let then = self.template(then)?;
                let otherwise = match otherwise {
                    Some(compiled) => Some(self.template(compiled)?),
                    None => None,
                };
                Ok(template(Box::new(move |env| {
                    if test(env) {
                        then(env)
                    } else {
                        otherwise.as_ref().map(|eval| eval(env)).unwrap_or_default()
                    }
                })))
            }
            "concat" => {
                let ([], items) = function.expect_some_arguments()?;
                let items = self.many(items)?;
                Ok(template(Box::new(move |env| {
                    let mut out = Styled::new();
                    for item in &items {
                        out.push(item(env));
                    }
                    out
                })))
            }
            "separate" | "join" => {
                let skip_empty = function.name == "separate";
                let ([separator], items) = function.expect_some_arguments()?;
                let separator = self.styled(separator)?;
                let items = self.many(items)?;
                Ok(template(Box::new(move |env| {
                    let mut out = Styled::new();
                    let mut first = true;
                    for item in &items {
                        let rendered = item(env);
                        if skip_empty && rendered.is_empty() {
                            continue;
                        }
                        if !first {
                            out.push(separator(env));
                        }
                        first = false;
                        out.push(rendered);
                    }
                    out
                })))
            }
            "surround" => {
                let [prefix, suffix, content] = function.expect_exact_arguments()?;
                let (prefix, suffix, content) = (
                    self.styled(prefix)?,
                    self.styled(suffix)?,
                    self.styled(content)?,
                );
                Ok(template(Box::new(move |env| {
                    let inner = content(env);
                    if inner.is_empty() {
                        return Styled::new();
                    }
                    let mut out = prefix(env);
                    out.push(inner);
                    out.push(suffix(env));
                    out
                })))
            }
            "coalesce" => {
                let ([], items) = function.expect_some_arguments()?;
                let items = self.many(items)?;
                Ok(template(Box::new(move |env| {
                    items
                        .iter()
                        .map(|item| item(env))
                        .find(|rendered| !rendered.is_empty())
                        .unwrap_or_default()
                })))
            }
            "label" => {
                let [name, content] = function.expect_exact_arguments()?;
                let (name, content) = (self.text(name)?, self.styled(content)?);
                Ok(template(Box::new(move |env| {
                    let labels: Vec<Rc<str>> = name(env).split_whitespace().map(Rc::from).collect();
                    content(env).labelled(&labels)
                })))
            }
            "color" => {
                let [color, content] = function.expect_exact_arguments()?;
                let (color, content) = (self.text(color)?, self.styled(content)?);
                Ok(template(Box::new(move |env| {
                    let rendered = content(env);
                    match crate::render::parse_rgb(&color(env)) {
                        Some(rgb) => rendered.colored(rgb),
                        None => rendered,
                    }
                })))
            }
            "background" => {
                let [color, content] = function.expect_exact_arguments()?;
                let (color, content) = (self.text(color)?, self.styled(content)?);
                Ok(template(Box::new(move |env| {
                    let rendered = content(env);
                    match crate::render::parse_rgb(&color(env)) {
                        Some(rgb) => rendered.backgrounded(rgb),
                        None => rendered,
                    }
                })))
            }
            "hyperlink" => {
                let [url, text] = function.expect_exact_arguments()?;
                let (url, text) = (self.text(url)?, self.styled(text)?);
                Ok(template(Box::new(move |env| {
                    let url = url(env);
                    let rendered = text(env);
                    if url.is_empty() {
                        rendered
                    } else {
                        rendered.linked(&url)
                    }
                })))
            }
            "row" => {
                let ([], cells) = function.expect_some_arguments()?;
                let cells = self.many(cells)?;
                Ok(template(Box::new(move |env| {
                    Styled::row(cells.iter().map(|cell| cell(env)).collect())
                })))
            }
            "pad_start" | "pad_end" | "pad_centered" => {
                let (start, end) = match function.name {
                    "pad_start" => (true, false),
                    "pad_end" => (false, true),
                    _ => (true, true),
                };
                let ([width, content], [fill]) = function.expect_arguments()?;
                let width = self.integer(width)?;
                let content = self.styled(content)?;
                let fill = fill.map(|node| self.text(node)).transpose()?;
                Ok(template(Box::new(move |env| {
                    let width = usize::try_from(width(env).as_int()).unwrap_or(0);
                    let fill = fill.as_ref().map(|fill| fill(env)).unwrap_or_default();
                    pad(&content(env), width, &fill, start, end)
                })))
            }
            "truncate_start" | "truncate_end" => {
                let at_end = function.name == "truncate_end";
                let ([width, content], [ellipsis]) = function.expect_arguments()?;
                let width = self.integer(width)?;
                let content = self.styled(content)?;
                let ellipsis = ellipsis.map(|node| self.styled(node)).transpose()?;
                Ok(template(Box::new(move |env| {
                    let width = usize::try_from(width(env).as_int()).unwrap_or(0);
                    let ellipsis = ellipsis.as_ref().map(|e| e(env)).unwrap_or_default();
                    let rendered = content(env);
                    if at_end {
                        rendered.truncate_end(width, &ellipsis)
                    } else {
                        rendered.truncate_start(width, &ellipsis)
                    }
                })))
            }
            "indent" => {
                let [prefix, content] = function.expect_exact_arguments()?;
                let (prefix, content) = (self.styled(prefix)?, self.styled(content)?);
                Ok(template(Box::new(move |env| {
                    content(env).indent(&prefix(env))
                })))
            }
            "stringify" => {
                let [content] = function.expect_exact_arguments()?;
                let content = self.text(content)?;
                Ok(Compiled::new(Type::String, move |env| {
                    Value::String(content(env))
                }))
            }
            "json" => {
                let [value] = function.expect_exact_arguments()?;
                let value = self.expr(value)?.eval;
                Ok(Compiled::new(Type::String, move |env| {
                    Value::String(value(env).to_json().to_string())
                }))
            }
            name => {
                let candidates = jj_dsl::dsl_util::collect_similar(name, FUNCTION_NAMES);
                Err(Fail::Here(TemplateParseError::with_span(
                    TemplateParseErrorKind::NoSuchFunction {
                        name: name.to_owned(),
                        candidates,
                    },
                    function.name_span,
                )))
            }
        }
    }

    fn no_such_method(&self, ty: &Type, function: &FunctionCallNode<'_>, names: &[String]) -> Fail {
        Fail::Here(TemplateParseError::with_span(
            TemplateParseErrorKind::NoSuchMethod {
                type_name: ty.to_string(),
                name: function.name.to_owned(),
                candidates: jj_dsl::dsl_util::collect_similar(function.name, names),
            },
            function.name_span,
        ))
    }

    fn method(&mut self, object: Compiled, function: &FunctionCallNode<'_>) -> Result<Compiled> {
        let ty = object.ty.clone();
        let names = |list: &[&str]| {
            list.iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        match &ty {
            Type::Object(type_name) => {
                let Some(field) = self
                    .engine
                    .schema
                    .get(type_name)
                    .and_then(|object| object.fields.get(function.name))
                    .cloned()
                else {
                    let fields: Vec<String> = self
                        .engine
                        .schema
                        .get(type_name)
                        .map(|object| object.fields.keys().cloned().collect())
                        .unwrap_or_default();
                    return Err(self.no_such_method(&ty, function, &fields));
                };
                function.expect_no_arguments()?;
                if self.live {
                    self.used
                        .insert((type_name.to_string(), function.name.to_owned()));
                }
                let default = default_value(&field.ty);
                let key = function.name.to_owned();
                let eval = object.eval;
                Ok(Compiled {
                    ty: field.ty,
                    eval: Rc::new(move |env| match eval(env) {
                        Value::Object(found) => {
                            found.get(&key).cloned().unwrap_or_else(|| default.clone())
                        }
                        _ => default.clone(),
                    }),
                    constant: None,
                    label: Some(Rc::from(function.name)),
                })
            }
            Type::String => self.string_method(object, function, &names(STRING_METHODS)),
            Type::Timestamp => self.timestamp_method(object, function, &names(TIMESTAMP_METHODS)),
            Type::CommitId => self.commit_id_method(object, function, &names(COMMIT_ID_METHODS)),
            Type::ShortestIdPrefix => {
                self.shortest_id_method(object, function, &names(SHORTEST_ID_METHODS))
            }
            Type::List(item) => self.list_method(object, item, function, &names(LIST_METHODS)),
            Type::Integer | Type::Boolean | Type::Template => {
                Err(self.no_such_method(&ty, function, &[]))
            }
        }
    }

    fn string_method(
        &mut self,
        object: Compiled,
        function: &FunctionCallNode<'_>,
        names: &[String],
    ) -> Result<Compiled> {
        let this = object.eval;
        let string = |f: fn(&str) -> String| {
            let this = Rc::clone(&this);
            Compiled::new(Type::String, move |env| {
                Value::String(f(this(env).as_str()))
            })
        };
        match function.name {
            "len" => {
                function.expect_no_arguments()?;
                Ok(Compiled::new(Type::Integer, move |env| {
                    Value::Integer(
                        i64::try_from(this(env).as_str().chars().count()).unwrap_or(i64::MAX),
                    )
                }))
            }
            "contains" => {
                let [needle] = function.expect_exact_arguments()?;
                if matches!(needle.kind, ExpressionKind::Pattern(_)) {
                    let matcher = tp::expect_string_pattern(needle)?.to_matcher();
                    return Ok(Compiled::new(Type::Boolean, move |env| {
                        Value::Boolean(matcher.is_match(this(env).as_str()))
                    }));
                }
                let needle = self.text(needle)?;
                Ok(Compiled::new(Type::Boolean, move |env| {
                    let needle = needle(env);
                    Value::Boolean(this(env).as_str().contains(&needle))
                }))
            }
            "starts_with" | "ends_with" => {
                let start = function.name == "starts_with";
                let [needle] = function.expect_exact_arguments()?;
                let needle = self.text(needle)?;
                Ok(Compiled::new(Type::Boolean, move |env| {
                    let needle = needle(env);
                    let haystack = this(env);
                    Value::Boolean(if start {
                        haystack.as_str().starts_with(&needle)
                    } else {
                        haystack.as_str().ends_with(&needle)
                    })
                }))
            }
            "first_line" => {
                function.expect_no_arguments()?;
                Ok(string(|text| text.lines().next().unwrap_or("").to_owned()))
            }
            "upper" => {
                function.expect_no_arguments()?;
                Ok(string(str::to_uppercase))
            }
            "lower" => {
                function.expect_no_arguments()?;
                Ok(string(str::to_lowercase))
            }
            "trim" => {
                function.expect_no_arguments()?;
                Ok(string(|text| text.trim().to_owned()))
            }
            "lines" => {
                function.expect_no_arguments()?;
                Ok(Compiled::new(Type::list(Type::String), move |env| {
                    Value::list(this(env).as_str().lines().map(Value::from))
                }))
            }
            "substr" => {
                let ([start], [end]) = function.expect_arguments()?;
                let start = self.integer(start)?;
                let end = end.map(|node| self.integer(node)).transpose()?;
                Ok(Compiled::new(Type::String, move |env| {
                    let text = this(env).as_str().to_owned();
                    let chars: Vec<char> = text.chars().collect();
                    let len = i64::try_from(chars.len()).unwrap_or(i64::MAX);
                    let clamp = |index: i64| {
                        let index = if index < 0 { len + index } else { index };
                        usize::try_from(index.clamp(0, len)).unwrap_or(0)
                    };
                    let from = clamp(start(env).as_int());
                    let to = end
                        .as_ref()
                        .map_or(chars.len(), |end| clamp(end(env).as_int()));
                    Value::String(chars[from.min(to)..to].iter().collect())
                }))
            }
            "replace" => {
                let [from, to] = function.expect_exact_arguments()?;
                let (from, to) = (self.text(from)?, self.text(to)?);
                Ok(Compiled::new(Type::String, move |env| {
                    let (from, to) = (from(env), to(env));
                    let text = this(env);
                    if from.is_empty() {
                        return Value::String(text.as_str().to_owned());
                    }
                    Value::String(text.as_str().replace(&from, &to))
                }))
            }
            _ => Err(self.no_such_method(&Type::String, function, names)),
        }
    }

    fn commit_id_method(
        &mut self,
        object: Compiled,
        function: &FunctionCallNode<'_>,
        names: &[String],
    ) -> Result<Compiled> {
        let this = object.eval;
        let id = move |env: &mut Env<'_>| match this(env) {
            Value::CommitId(id) => id,
            other => CommitId::new(other.as_str(), 0),
        };
        let length = |eval: Option<Eval>, fallback: i64| {
            move |env: &mut Env<'_>| {
                let value = eval.as_ref().map_or(fallback, |eval| eval(env).as_int());
                usize::try_from(value.max(0)).unwrap_or(0)
            }
        };
        match function.name {
            "normal_hex" => {
                function.expect_no_arguments()?;
                Ok(Compiled::new(Type::String, move |env| {
                    Value::String(id(env).hex().to_owned())
                }))
            }
            "short" => {
                let ([], [len]) = function.expect_arguments()?;
                let len = length(len.map(|node| self.integer(node)).transpose()?, SHORT_LEN);
                Ok(Compiled::new(Type::String, move |env| {
                    let len = len(env);
                    Value::String(id(env).short(len))
                }))
            }
            "shortest" => {
                let ([], [min_len]) = function.expect_arguments()?;
                let min_len = length(min_len.map(|node| self.integer(node)).transpose()?, 0);
                Ok(Compiled::new(Type::ShortestIdPrefix, move |env| {
                    let min_len = min_len(env);
                    Value::ShortestIdPrefix(id(env).shortest(min_len))
                }))
            }
            _ => Err(self.no_such_method(&Type::CommitId, function, names)),
        }
    }

    fn shortest_id_method(
        &mut self,
        object: Compiled,
        function: &FunctionCallNode<'_>,
        names: &[String],
    ) -> Result<Compiled> {
        let this = object.eval;
        let id = move |env: &mut Env<'_>| match this(env) {
            Value::ShortestIdPrefix(id) => id,
            _ => ShortestIdPrefix::default(),
        };
        function.expect_no_arguments()?;
        match function.name {
            "prefix" => Ok(Compiled::new(Type::String, move |env| {
                Value::String(id(env).prefix)
            })),
            "rest" => Ok(Compiled::new(Type::String, move |env| {
                Value::String(id(env).rest)
            })),
            "upper" | "lower" => {
                let upper = function.name == "upper";
                Ok(Compiled::new(Type::ShortestIdPrefix, move |env| {
                    let id = id(env);
                    let case = |text: String| {
                        if upper {
                            text.to_ascii_uppercase()
                        } else {
                            text.to_ascii_lowercase()
                        }
                    };
                    Value::ShortestIdPrefix(ShortestIdPrefix {
                        prefix: case(id.prefix),
                        rest: case(id.rest),
                    })
                }))
            }
            _ => Err(self.no_such_method(&Type::ShortestIdPrefix, function, names)),
        }
    }

    fn timestamp_method(
        &mut self,
        object: Compiled,
        function: &FunctionCallNode<'_>,
        names: &[String],
    ) -> Result<Compiled> {
        let this = object.eval;
        let at = move |env: &mut Env<'_>| match this(env) {
            Value::Timestamp(at) => at,
            _ => jiff::Timestamp::UNIX_EPOCH,
        };
        match function.name {
            "ago" => {
                function.expect_no_arguments()?;
                Ok(Compiled::new(Type::String, move |env| {
                    Value::String(ago(at(env)))
                }))
            }
            "date" => {
                function.expect_no_arguments()?;
                Ok(Compiled::new(Type::String, move |env| {
                    Value::String(local(at(env)).strftime("%Y-%m-%d").to_string())
                }))
            }
            "unix" => {
                function.expect_no_arguments()?;
                Ok(Compiled::new(Type::Integer, move |env| {
                    Value::Integer(at(env).as_second())
                }))
            }
            "format" => {
                let [format] = function.expect_exact_arguments()?;
                let format = tp::expect_string_literal(format)?.to_owned();
                let probe = jiff::Timestamp::UNIX_EPOCH.to_zoned(jiff::tz::TimeZone::UTC);
                if let Err(error) = jiff::fmt::strtime::format(&format, &probe) {
                    return Err(expression_error(
                        format!("Invalid time format: {error}"),
                        function.args_span,
                    ));
                }
                Ok(Compiled::new(Type::String, move |env| {
                    Value::String(
                        jiff::fmt::strtime::format(&format, &local(at(env))).unwrap_or_default(),
                    )
                }))
            }
            _ => Err(self.no_such_method(&Type::Timestamp, function, names)),
        }
    }

    fn lambda(&mut self, node: &ExpressionNode<'_>, item: &Type) -> Result<Compiled> {
        let lambda = tp::expect_lambda(node)?;
        let [param] = lambda.params.as_slice() else {
            return Err(expression_error(
                "Expected a lambda with one parameter, such as `|item| ...`",
                lambda.params_span,
            ));
        };
        self.locals.push(((*param).to_owned(), item.clone()));
        let body = self.expr(&lambda.body);
        self.locals.pop();
        body
    }

    fn list_method(
        &mut self,
        object: Compiled,
        item: &Type,
        function: &FunctionCallNode<'_>,
        names: &[String],
    ) -> Result<Compiled> {
        let this = object.eval;
        let slot = self.locals.len();
        let each = move |env: &mut Env<'_>, value: &Value, f: &dyn Fn(&mut Env<'_>) -> Value| {
            env.locals.truncate(slot);
            env.locals.push(value.clone());
            let out = f(env);
            env.locals.truncate(slot);
            out
        };
        match function.name {
            "len" => {
                function.expect_no_arguments()?;
                Ok(Compiled::new(Type::Integer, move |env| {
                    Value::Integer(i64::try_from(this(env).as_list().len()).unwrap_or(i64::MAX))
                }))
            }
            "first" => {
                function.expect_no_arguments()?;
                let default = default_value(item);
                Ok(Compiled::new(item.clone(), move |env| {
                    this(env)
                        .as_list()
                        .first()
                        .cloned()
                        .unwrap_or_else(|| default.clone())
                }))
            }
            "take" | "skip" => {
                let take = function.name == "take";
                let [count] = function.expect_exact_arguments()?;
                let count = self.integer(count)?;
                Ok(Compiled::new(Type::list(item.clone()), move |env| {
                    let count = usize::try_from(count(env).as_int()).unwrap_or(0);
                    let list = this(env);
                    let items = list.as_list();
                    let picked = if take {
                        &items[..count.min(items.len())]
                    } else {
                        &items[count.min(items.len())..]
                    };
                    Value::list(picked.iter().cloned())
                }))
            }
            "join" => {
                let [separator] = function.expect_exact_arguments()?;
                let separator = self.styled(separator)?;
                let style = self.style_fn(item)?;
                Ok(Compiled::new(Type::Template, move |env| {
                    let mut out = Styled::new();
                    let list = this(env);
                    for (index, value) in list.as_list().iter().enumerate() {
                        if index > 0 {
                            out.push(separator(env));
                        }
                        out.push(style(value));
                    }
                    Value::Template(out)
                }))
            }
            "map" => {
                let [lambda] = function.expect_exact_arguments()?;
                let body = self.lambda(lambda, item)?;
                let ty = Type::list(body.ty.clone());
                let body = body.eval;
                Ok(Compiled::new(ty, move |env| {
                    let list = this(env);
                    Value::list(
                        list.as_list()
                            .iter()
                            .map(|value| each(env, value, &*body))
                            .collect::<Vec<_>>(),
                    )
                }))
            }
            "filter" | "any" | "all" => {
                let [lambda] = function.expect_exact_arguments()?;
                let body = self.lambda(lambda, item)?;
                let test = self.boolean(&body, lambda.span)?;
                let test: Eval = Rc::new(move |env| Value::Boolean(test(env)));
                let kind: &'static str = match function.name {
                    "any" => "any",
                    "all" => "all",
                    _ => "filter",
                };
                let ty = if kind == "filter" {
                    Type::list(item.clone())
                } else {
                    Type::Boolean
                };
                Ok(Compiled::new(ty, move |env| {
                    let list = this(env);
                    let mut keep = Vec::new();
                    let mut any = false;
                    let mut all = true;
                    for value in list.as_list() {
                        let passed = each(env, value, &*test).as_bool();
                        any |= passed;
                        all &= passed;
                        if passed {
                            keep.push(value.clone());
                        }
                    }
                    match kind {
                        "any" => Value::Boolean(any),
                        "all" => Value::Boolean(all),
                        _ => Value::list(keep),
                    }
                }))
            }
            _ => Err(self.no_such_method(&Type::list(item.clone()), function, names)),
        }
    }
}

fn local(at: jiff::Timestamp) -> jiff::Zoned {
    at.to_zoned(jiff::tz::TimeZone::system())
}

pub fn ago(at: jiff::Timestamp) -> String {
    let elapsed = std::time::Duration::try_from(jiff::Timestamp::now().duration_since(at))
        .unwrap_or_default();
    timeago::Formatter::new().convert(elapsed)
}
