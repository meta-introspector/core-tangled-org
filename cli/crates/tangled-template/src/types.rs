use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    String,
    Integer,
    Boolean,
    Timestamp,
    CommitId,
    ShortestIdPrefix,
    Template,
    List(Box<Type>),
    Object(Rc<str>),
}

impl Type {
    pub fn list(item: Type) -> Self {
        Self::List(Box::new(item))
    }

    pub fn object(name: &str) -> Self {
        Self::Object(Rc::from(name))
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String => f.write_str("String"),
            Self::Integer => f.write_str("Integer"),
            Self::Boolean => f.write_str("Boolean"),
            Self::Timestamp => f.write_str("Timestamp"),
            Self::CommitId => f.write_str("CommitId"),
            Self::ShortestIdPrefix => f.write_str("ShortestIdPrefix"),
            Self::Template => f.write_str("Template"),
            Self::List(item) => write!(f, "List<{item}>"),
            Self::Object(name) => f.write_str(name),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Field {
    pub ty: Type,
    pub doc: String,
}

#[derive(Clone, Debug)]
pub struct ObjectType {
    pub name: String,
    pub doc: String,
    pub display: Option<String>,
    pub label_with_text: bool,
    pub fields: BTreeMap<String, Field>,
}

impl ObjectType {
    pub fn new(name: impl Into<String>, doc: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            doc: doc.into(),
            display: None,
            label_with_text: false,
            fields: BTreeMap::new(),
        }
    }

    pub fn display(mut self, key: impl Into<String>) -> Self {
        self.display = Some(key.into());
        self
    }

    pub fn label_with_text(mut self) -> Self {
        self.label_with_text = true;
        self
    }

    pub fn field(mut self, name: impl Into<String>, ty: Type, doc: impl Into<String>) -> Self {
        self.fields.insert(
            name.into(),
            Field {
                ty,
                doc: doc.into(),
            },
        );
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub types: BTreeMap<String, ObjectType>,
}

impl Schema {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, object: ObjectType) -> Self {
        self.types.insert(object.name.clone(), object);
        self
    }

    pub fn get(&self, name: &str) -> Option<&ObjectType> {
        self.types.get(name)
    }

    pub fn display_key(&self, ty: &Type) -> Option<&str> {
        match ty {
            Type::Timestamp => Some("timestamp"),
            Type::Object(name) => self.get(name).and_then(|object| object.display.as_deref()),
            _ => None,
        }
    }

    pub fn type_label(&self, ty: &Type) -> Option<String> {
        match ty {
            Type::Timestamp => Some("timestamp".to_owned()),
            Type::Object(name) => self.get(name).map(|object| {
                object
                    .display
                    .clone()
                    .unwrap_or_else(|| snake(&object.name))
            }),
            _ => None,
        }
    }
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (index, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}
