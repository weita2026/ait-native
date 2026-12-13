// Generate request schemas from the real named Rust binding declarations.
use ait_core::json_support::{json, JsonMap, JsonValue};
use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use syn::parse::Parser;

fn camel(value: &str) -> String {
    value
        .split('_')
        .enumerate()
        .map(|(index, part)| {
            if index == 0 {
                part.to_string()
            } else {
                let mut chars = part.chars();
                chars
                    .next()
                    .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                    .unwrap_or_default()
            }
        })
        .collect()
}
fn json_value() -> JsonValue {
    json!({"type":["null","boolean","number","string","array","object"]})
}

fn type_schema(
    ty: &syn::Type,
    structures: &BTreeMap<String, syn::ItemStruct>,
    module: &str,
    camel_fields: bool,
    depth: usize,
) -> JsonValue {
    assert!(
        depth < 32,
        "Recursive native request type must be classified explicitly."
    );
    match ty {
        syn::Type::Reference(reference) => {
            type_schema(&reference.elem, structures, module, camel_fields, depth + 1)
        }
        syn::Type::Slice(slice) => {
            json!({"type":"array","items":type_schema(&slice.elem,structures,module,camel_fields,depth+1)})
        }
        syn::Type::Path(path) => {
            let segment = path.path.segments.last().unwrap();
            let name = segment.ident.to_string();
            let argument = || {
                let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
                    panic!("Expected generic argument in {name}")
                };
                arguments
                    .args
                    .iter()
                    .find_map(|argument| {
                        if let syn::GenericArgument::Type(ty) = argument {
                            Some(ty)
                        } else {
                            None
                        }
                    })
                    .unwrap()
            };
            match name.as_str() {
                "String" | "str" | "Path" | "PathBuf" => json!({"type":"string"}),
                "bool" => json!({"type":"boolean"}),
                "u8" | "u16" | "u32" | "u64" | "usize" => json!({"type":"integer","minimum":0}),
                "i8" | "i16" | "i32" | "i64" | "isize" => json!({"type":"integer"}),
                "f32" | "f64" => json!({"type":"number"}),
                "Option" => {
                    json!({"anyOf":[type_schema(argument(),structures,module,camel_fields,depth+1),{"type":"null"}]})
                }
                "Vec" => {
                    json!({"type":"array","items":type_schema(argument(),structures,module,camel_fields,depth+1)})
                }
                "JsonInput" | "JsonValue" | "Value" | "Bound" | "PyAny" => json_value(),
                "PyDict" => json!({"type":"object","additionalProperties":json_value()}),
                name => {
                    let qualified = path
                        .path
                        .segments
                        .iter()
                        .map(|segment| segment.ident.to_string())
                        .filter(|segment| segment != "crate" && segment != "super")
                        .collect::<Vec<_>>()
                        .join("::");
                    let key = if structures.contains_key(&format!("{module}::{qualified}")) {
                        format!("{module}::{qualified}")
                    } else if structures.contains_key(&qualified) {
                        qualified
                    } else {
                        let keys = structures
                            .keys()
                            .filter(|key| key.ends_with(&format!("::{name}")))
                            .collect::<Vec<_>>();
                        assert_eq!(
                            keys.len(),
                            1,
                            "Unclassified or ambiguous native request type {module}::{qualified}"
                        );
                        keys[0].clone()
                    };
                    let structure = structures.get(&key).unwrap();
                    let declared_module = key.rsplit_once("::").unwrap().0;
                    let mut properties = JsonMap::new();
                    let mut required = Vec::new();
                    for field in &structure.fields {
                        let name = field
                            .ident
                            .as_ref()
                            .expect("Named native request field")
                            .to_string();
                        let name = if camel_fields { camel(&name) } else { name };
                        if !optional(&field.ty) {
                            required.push(name.clone());
                        }
                        properties.insert(
                            name,
                            type_schema(
                                &field.ty,
                                structures,
                                declared_module,
                                camel_fields,
                                depth + 1,
                            ),
                        );
                    }
                    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
                }
            }
        }
        _ => panic!(
            "Unclassified native request syntax {}",
            ty.to_token_stream()
        ),
    }
}
fn optional(ty: &syn::Type) -> bool {
    matches!(ty,syn::Type::Path(path) if path.path.segments.last().is_some_and(|segment|segment.ident=="Option"))
}

fn py_name(function: &syn::ItemFn) -> Option<String> {
    for attr in &function.attrs {
        if attr.path().is_ident("pyfunction") {
            if let syn::Meta::List(list) = &attr.meta {
                let args = list
                    .parse_args_with(
                        syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
                    )
                    .unwrap();
                for arg in args {
                    if let syn::Meta::NameValue(value) = arg {
                        if value.path.is_ident("name") {
                            if let syn::Expr::Lit(literal) = value.value {
                                if let syn::Lit::Str(name) = literal.lit {
                                    return Some(name.value());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}
fn py_defaults(function: &syn::ItemFn) -> BTreeMap<String, JsonValue> {
    let mut result = BTreeMap::new();
    for attr in &function.attrs {
        if !attr.path().is_ident("pyo3") {
            continue;
        }
        let syn::Meta::List(list) = &attr.meta else {
            continue;
        };
        for token in list.tokens.clone() {
            let proc_macro2::TokenTree::Group(group) = token else {
                continue;
            };
            let mut segments = vec![Vec::new()];
            for token in group.stream() {
                if token.to_string() == "," {
                    segments.push(Vec::new());
                } else {
                    segments.last_mut().unwrap().push(token);
                }
            }
            for segment in segments {
                let Some(equal) = segment.iter().position(|token| token.to_string() == "=") else {
                    continue;
                };
                if equal != 1 {
                    continue;
                }
                let name = segment[0].to_string();
                let value: proc_macro2::TokenStream = segment.into_iter().skip(2).collect();
                let expression = syn::parse2::<syn::Expr>(value.clone()).unwrap();
                let default = match expression {
                    syn::Expr::Lit(literal) => match literal.lit {
                        syn::Lit::Str(value) => json!({"default":value.value()}),
                        syn::Lit::Bool(value) => json!({"default":value.value}),
                        syn::Lit::Int(value) => {
                            json!({"default":value.base10_parse::<i64>().unwrap()})
                        }
                        _ => json!({"default_expression":value.to_string()}),
                    },
                    syn::Expr::Path(path) if path.path.is_ident("None") => json!({"default":null}),
                    syn::Expr::Call(call)
                        if call.func.to_token_stream().to_string() == "Vec :: new" =>
                    {
                        json!({"default":[]})
                    }
                    _ => json!({"default_expression":value.to_string()}),
                };
                result.insert(name, default);
            }
        }
    }
    result
}
fn source_files(directory: &Path) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            result.extend(source_files(&path));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            result.push(path);
        }
    }
    result.sort();
    result
}
pub(super) fn generate() -> JsonValue {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = crate_root.ancestors().nth(3).unwrap();
    let napi = crate_root.join("../ait-napi/src");
    let py = crate_root.join("../ait-py/src/exports");
    let mut structures = BTreeMap::new();
    let mut functions = Vec::new();
    let mut sources = JsonMap::new();
    sources.insert(
        "rust/crates/ait-cli/src/cli_result/requests.rs".into(),
        json!(format!(
            "{:x}",
            Sha256::digest(include_bytes!("../cli_result/requests.rs"))
        )),
    );
    let mut files = source_files(&napi);
    files.extend([
        py.join("binding_cli_completions.rs"),
        py.join("cli_result.rs"),
    ]);
    let descriptors = crate::cli_result::command_descriptors();
    let mut typed = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        let source_path = file.canonicalize().unwrap();
        let source_path = source_path
            .strip_prefix(repo_root.canonicalize().unwrap())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        sources.insert(
            source_path.clone(),
            json!(format!("{:x}", Sha256::digest(source.as_bytes()))),
        );
        let module = file.file_stem().unwrap().to_string_lossy().to_string();
        let python = file.starts_with(&py);
        for item in syn::parse_file(&source).unwrap().items {
            match item {
                syn::Item::Struct(structure) if !python => {
                    structures.insert(format!("{module}::{}", structure.ident), structure);
                }
                syn::Item::Fn(function) => {
                    let name = if python {
                        py_name(&function)
                    } else {
                        Some(function.sig.ident.to_string())
                    };
                    if let Some(name) = name.filter(|name| name.starts_with("cli_")) {
                        functions.push((
                            python,
                            name,
                            module.clone(),
                            source_path.clone(),
                            function,
                        ));
                    }
                }
                syn::Item::Macro(item)
                    if (python && item.mac.path.is_ident("cli_vocabulary_facade"))
                        || (!python
                            && item.mac.path.is_ident("facade")
                            && module == "cli_result") =>
                {
                    let args =
                        syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated
                            .parse2(item.mac.tokens)
                            .unwrap()
                            .into_iter()
                            .collect::<Vec<_>>();
                    let name = if python {
                        let syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(name),
                            ..
                        }) = &args[1]
                        else {
                            panic!("Vocabulary facade requires its exact Python export");
                        };
                        name.value()
                    } else {
                        args[0].to_token_stream().to_string()
                    };
                    let descriptor = descriptors
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|descriptor| descriptor["rust_export"] == name)
                        .unwrap_or_else(|| panic!("Missing typed request descriptor for {name}"));
                    typed.push((python, name, source_path.clone(), descriptor));
                }
                _ => {}
            }
        }
    }
    let mut result =
        json!({"schema":"ait.native-cli-requests/v1","sources":sources,"napi":{},"python":{}});
    for (python, name, source, descriptor) in typed {
        let mut required = Vec::new();
        let mut properties = JsonMap::new();
        for field in descriptor["request"]["fields"].as_array().unwrap() {
            let key = field["name"].as_str().unwrap();
            if field["required"] == true {
                required.push(key);
            }
            let mut schema = field.as_object().unwrap().clone();
            for control in ["name", "required", "nullable"] {
                schema.remove(control);
            }
            let mut schema = JsonValue::Object(schema);
            if field["nullable"] == true {
                schema = json!({"anyOf":[schema,{"type":"null"}],"default":field["default"]});
            }
            properties.insert(key.into(), schema);
        }
        result[if python { "python" } else { "napi" }][&name] = json!({
           "export":if python {name.clone()} else {camel(&name)},
           "source_path":source,"parameters":["root","request"],
           "request_schema":{"type":"object","required":["root","request"],"additionalProperties":false,
               "properties":{"root":{"type":"string"},"request":{"type":"object","required":required,
                   "additionalProperties":false,"properties":properties}}}
        });
    }
    for (python, name, module, source, function) in functions {
        let defaults = if python {
            py_defaults(&function)
        } else {
            BTreeMap::new()
        };
        let mut properties = JsonMap::new();
        let mut required = Vec::new();
        let mut order = Vec::new();
        for argument in &function.sig.inputs {
            let syn::FnArg::Typed(argument) = argument else {
                panic!("Native facade must be a free function.")
            };
            let syn::Pat::Ident(pattern) = &*argument.pat else {
                panic!("Named native semantic argument required.")
            };
            let field = pattern.ident.to_string();
            if python && field == "py" {
                continue;
            }
            let field_name = if python { field.clone() } else { camel(&field) };
            order.push(field_name.clone());
            if !optional(&argument.ty) && !defaults.contains_key(&field) {
                required.push(field_name.clone());
            }
            let mut schema = type_schema(&argument.ty, &structures, &module, !python, 0);
            if let Some(default) = defaults.get(&field) {
                for (key, value) in default.as_object().unwrap() {
                    schema[key] = value.clone();
                }
            }
            properties.insert(field_name, schema);
        }
        let language = if python { "python" } else { "napi" };
        result[language][&name] = json!({"export":if python{name.clone()}else{camel(&name)},"source_path":source,"parameters":order,"request_schema":{"type":"object","required":required,"properties":properties,"additionalProperties":false}});
    }
    result
}

#[test]
fn native_cli_request_schemas_match_actual_binding_declarations() {
    let actual = generate();
    for entry in crate::cli_registry::COMMANDS {
        if entry.policy == crate::cli_registry::ExitPolicy::ForwardChild {
            continue;
        }
        let name = format!("cli_{}", entry.id.as_str().replace(['.', '-'], "_"));
        for language in ["napi", "python"] {
            assert!(
                actual[language][&name].is_object(),
                "Missing {language} native facade {name}"
            );
        }
    }
    for language in ["napi", "python"] {
        assert_eq!(
            actual[language].as_object().unwrap().len(),
            crate::cli_registry::COMMANDS.len() - 1 + 5,
            "All native completions and pure controls must be classified."
        );
    }
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_cli_requests.json");
    if std::env::var_os("AIT_UPDATE_CLI_METADATA").as_deref() == Some(std::ffi::OsStr::new("1")) {
        std::fs::write(
            path,
            crate::json_support::encode_value_pretty_with_newline(&actual, "Native CLI requests")
                .unwrap(),
        )
        .unwrap();
    } else {
        let expected = ait_core::json_support::JsonCodec::parse_slice_with_error_prefix(
            include_bytes!("../../tests/fixtures/native_cli_requests.json"),
            "Native CLI requests",
        )
        .unwrap();
        assert_eq!(
            actual, expected,
            "Regenerate native request metadata from the reviewed Rust declarations."
        );
    }
}
