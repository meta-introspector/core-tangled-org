// the cloudflare artifacts binding. workers-rs has no wrapper for it, so its
// methods are called through js; shapes per developers.cloudflare.com/artifacts

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use worker::Env;

use crate::error::KnotError;

pub struct Artifacts {
    binding: JsValue,
}

pub struct CreatedRepo {
    pub name: String,
    pub remote: String,
}

pub struct MintedToken {
    pub plaintext: String,
    pub expires_millis: i64,
}

fn js_error(context: &str, error: JsValue) -> KnotError {
    let code = Reflect::get(&error, &"code".into())
        .ok()
        .and_then(|code| code.as_string())
        .unwrap_or_default();
    let message = Reflect::get(&error, &"message".into())
        .ok()
        .and_then(|message| message.as_string())
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"));
    match code.as_str() {
        "ALREADY_EXISTS" => KnotError::Wire(knot_wire::WireError::conflict(message)),
        "NOT_FOUND" => KnotError::Wire(knot_wire::WireError::not_found(message)),
        _ => KnotError::upstream(format!("artifacts {context}: {message}")),
    }
}

async fn call(target: &JsValue, method: &str, args: &[JsValue]) -> Result<JsValue, KnotError> {
    let function: Function = Reflect::get(target, &method.into())
        .map_err(|error| js_error(method, error))?
        .dyn_into()
        .map_err(|_| KnotError::internal(format!("artifacts binding has no {method}()")))?;
    let array = js_sys::Array::new();
    args.iter().for_each(|arg| {
        array.push(arg);
    });
    // Function.prototype.apply would itself be looked up on the rpc stub
    let returned =
        Reflect::apply(&function, target, &array).map_err(|error| js_error(method, error))?;
    // rpc results are thenable proxies, not Promise instances; resolve unwraps both
    JsFuture::from(Promise::resolve(&returned))
        .await
        .map_err(|error| js_error(method, error))
}

fn string_field(value: &JsValue, field: &str) -> Option<String> {
    Reflect::get(value, &field.into()).ok()?.as_string()
}

fn number_field(value: &JsValue, field: &str) -> Option<f64> {
    Reflect::get(value, &field.into()).ok()?.as_f64()
}

// "...?expires=<unix seconds>" on a token, else the field the binding returned
fn expiry_millis(token: &str, value: &JsValue) -> i64 {
    token
        .split_once("?expires=")
        .and_then(|(_, seconds)| seconds.parse::<i64>().ok())
        .map(|seconds| seconds * 1000)
        .or_else(|| {
            string_field(value, "expiresAt")
                .map(|at| js_sys::Date::parse(&at) as i64)
                .or_else(|| number_field(value, "expiresAt").map(|at| at as i64))
        })
        .unwrap_or(0)
}

impl Artifacts {
    pub fn from_env(env: &Env) -> Result<Self, KnotError> {
        let env: &JsValue = env.as_ref();
        let binding = Reflect::get(env, &"ARTIFACTS".into())
            .map_err(|_| KnotError::internal("ARTIFACTS binding missing"))?;
        if binding.is_undefined() {
            return Err(KnotError::internal("ARTIFACTS binding missing"));
        }
        Ok(Self { binding })
    }

    pub async fn create(&self, name: &str, default_branch: &str, description: &str) -> Result<CreatedRepo, KnotError> {
        let opts = Object::new();
        Reflect::set(&opts, &"setDefaultBranch".into(), &default_branch.into())
            .map_err(|error| js_error("create", error))?;
        Reflect::set(&opts, &"description".into(), &description.into())
            .map_err(|error| js_error("create", error))?;
        let created = call(&self.binding, "create", &[name.into(), opts.into()]).await?;
        Ok(CreatedRepo {
            name: string_field(&created, "name").unwrap_or_else(|| name.to_string()),
            remote: string_field(&created, "remote").ok_or_else(|| {
                let shape = js_sys::JSON::stringify(&created)
                    .ok()
                    .and_then(|text| text.as_string())
                    .unwrap_or_else(|| format!("{created:?}"));
                KnotError::upstream(format!("artifacts create returned no remote: {shape}"))
            })?,
        })
    }

    pub async fn delete(&self, name: &str) -> Result<bool, KnotError> {
        match call(&self.binding, "delete", &[name.into()]).await {
            Ok(deleted) => Ok(deleted.as_bool().unwrap_or(true)),
            Err(KnotError::Wire(error)) if error.status == http::StatusCode::NOT_FOUND => Ok(false),
            Err(error) => Err(error),
        }
    }

    async fn repo(&self, name: &str) -> Result<JsValue, KnotError> {
        call(&self.binding, "get", &[name.into()]).await
    }

    pub async fn create_token(&self, name: &str, scope: &str, ttl_seconds: u32) -> Result<MintedToken, KnotError> {
        let repo = self.repo(name).await?;
        let minted = call(&repo, "createToken", &[scope.into(), ttl_seconds.into()]).await?;
        let plaintext = string_field(&minted, "plaintext")
            .ok_or_else(|| KnotError::upstream("artifacts createToken returned no token"))?;
        let expires_millis = expiry_millis(&plaintext, &minted);
        Ok(MintedToken {
            plaintext,
            expires_millis,
        })
    }
}
