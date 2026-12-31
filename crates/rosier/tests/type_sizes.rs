//! No type grows into one that does everything. Every type of the two crates is measured from its
//! syntax tree, so a new one needs no entry here to be held to the limits.
//!
//! Tests may add what they need, so what only they build is not counted.

#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test may panic")]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{Attribute, FnArg, ImplItem, Item, Meta, Token, Type, Visibility};

/// The most a type may have. No type had 52 to 61 methods when this was set, so it parts the large
/// ones from the rest.
const METHODS: usize = 50;
const FIELDS: usize = 17;
const FILES: usize = 8;
/// A record such as the settings has a public field for each thing it holds, and little else.
const RECORD_FIELDS: usize = 23;
const RECORD_METHODS: usize = 7;
/// A type that borrows two or more others for a job changes their state and has none of its own.
/// Moving methods to such types does not make them fewer, so there is a limit for all of them
/// together too.
const BORROWER_METHODS: usize = 20;
const ALL_BORROWERS_METHODS: usize = 163;

/// The types over a limit, with their methods, fields and files as they are. A number here only
/// goes down. When a type has to grow, first look for the part of it with a job of its own. If
/// there is none, say above its line what it now does that no other type can.
const LARGE: [(&str, [usize; 3]); 11] = [
    ("app::Rosier", [153, 5, 47]),
    ("viewer::Viewer", [108, 17, 36]),
    ("pane::Pane", [96, 1, 9]),
    ("library::Library", [79, 5, 6]),
    ("boards::ui::BoardView", [70, 23, 6]),
    ("boards::Boards", [63, 8, 11]),
    ("browser::Browser", [62, 11, 16]),
    ("viewer::panes::Panes", [51, 8, 11]),
    ("app::Base", [46, 11, 22]),
    ("shell::Shell", [29, 7, 10]),
    ("both::Marker", [21, 3, 8]),
];

/// The functions outside of a large type that change all of it, which are methods by another name.
/// The first writes down what the viewer does. The second keeps a place in the library and in the
/// database at once.
const FREE: [&str; 2] = ["optrace::decoded(Viewer)", "saver::places::note_place(Library)"];

#[derive(Default)]
struct Size {
    methods: usize,
    fields: usize,
    files: BTreeSet<PathBuf>,
    /// Every field is public.
    record: bool,
    borrower: bool,
}

/// A method and where its `impl` is, until every type is known.
struct Method {
    of: String,
    module: String,
    file: Option<PathBuf>,
}

#[derive(Default)]
struct Sizes {
    /// By module and name.
    types: BTreeMap<(String, String), Size>,
    methods: Vec<Method>,
    /// Functions outside of an `impl`, with each type they change.
    free: Vec<(String, String)>,
}

/// Only built for tests.
fn for_tests(meta: &Meta) -> bool {
    let parts = |list: &syn::MetaList| list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated).unwrap();
    match meta {
        Meta::Path(path) => path.is_ident("test"),
        Meta::NameValue(value) => {
            let testing = |lit: &syn::Lit| matches!(lit, syn::Lit::Str(name) if name.value() == "testing");
            matches!(&value.value, syn::Expr::Lit(given) if testing(&given.lit))
        }
        Meta::List(list) if list.path.is_ident("any") => parts(list).iter().all(for_tests),
        Meta::List(list) if list.path.is_ident("all") => parts(list).iter().any(for_tests),
        Meta::List(_) => false,
    }
}

fn shipped(attrs: &[Attribute]) -> bool {
    let tests = |a: &Attribute| a.path().is_ident("cfg") && for_tests(&a.parse_args().unwrap());
    !attrs.iter().any(|a| a.path().is_ident("test") || tests(a))
}

fn name_of(ty: &Type) -> Option<String> {
    let Type::Path(path) = ty else { return None };
    Some(path.path.segments.last()?.ident.to_string())
}

/// The type that `ty` can change, if it is a `&mut`.
fn changed(ty: &Type) -> Option<String> {
    let Type::Reference(to) = ty else { return None };
    to.mutability.and_then(|_| name_of(&to.elem))
}

impl Sizes {
    fn of_crate(root: &Path) -> Self {
        let mut sizes = Self::default();
        sizes.read(root, "");
        sizes.count_methods();
        sizes
    }

    fn read(&mut self, file: &Path, module: &str) {
        let text = syn::parse_file(&std::fs::read_to_string(file).unwrap()).unwrap();
        if shipped(&text.attrs) {
            let root = module.is_empty();
            let under = if root { file.parent().unwrap().to_owned() } else { file.with_extension("") };
            self.items(&text.items, file, &under, module);
        }
    }

    fn items(&mut self, items: &[Item], file: &Path, under: &Path, module: &str) {
        for item in items {
            match item {
                Item::Mod(m) if shipped(&m.attrs) => {
                    let name = m.ident.to_string();
                    let inner =
                        [module, &name].iter().filter(|m| !m.is_empty()).copied().collect::<Vec<_>>().join("::");
                    match &m.content {
                        Some((_, items)) => self.items(items, file, &under.join(name), &inner),
                        None => self.read(&under.join(name).with_extension("rs"), &inner),
                    }
                }
                Item::Struct(s) if shipped(&s.attrs) => self.declare(module, &s.ident, s.fields.iter()),
                Item::Enum(e) if shipped(&e.attrs) => self.declare(module, &e.ident, [].iter()),
                Item::Impl(i) if shipped(&i.attrs) => {
                    let Some(of) = name_of(&i.self_ty) else { continue };
                    let methods = i.items.iter().filter(|i| matches!(i, ImplItem::Fn(f) if shipped(&f.attrs)));
                    let method = |_| Method { of: of.clone(), module: module.into(), file: Some(file.into()) };
                    self.methods.extend(methods.map(method));
                }
                Item::Fn(f) if shipped(&f.attrs) => {
                    let given = f.sig.inputs.iter().filter_map(|arg| match arg {
                        FnArg::Typed(arg) => changed(&arg.ty),
                        FnArg::Receiver(_) => None,
                    });
                    self.free.extend(given.map(|ty| (format!("{module}::{}", f.sig.ident), ty)));
                }
                Item::Macro(m) if m.ident.is_none() && shipped(&m.attrs) => self.made(m, module),
                _ => {}
            }
        }
    }

    fn declare<'a>(&mut self, module: &str, name: &syn::Ident, fields: impl Iterator<Item = &'a syn::Field>) {
        let fields: Vec<_> = fields.filter(|f| shipped(&f.attrs)).collect();
        let size = Size {
            fields: fields.len(),
            record: fields.iter().all(|f| matches!(f.vis, Visibility::Public(_))),
            borrower: fields.iter().filter(|f| changed(&f.ty).is_some()).count() > 1,
            ..Size::default()
        };
        self.types.insert((module.into(), name.to_string()), size);
    }

    /// The types and methods that a macro of ours writes. One that is not known here has to say
    /// what it makes, or a type could grow in it unseen.
    fn made(&mut self, made: &syn::ItemMacro, module: &str) {
        let by = made.mac.path.segments.last().unwrap().ident.to_string();
        let words = |input: ParseStream| {
            Attribute::parse_outer(input)?;
            let mut words = Vec::new();
            while !input.is_empty() {
                input.step(|at| {
                    words.extend(at.ident().map(|(word, _)| word));
                    let after = at.token_tree().map(|(_, after)| ((), after));
                    after.ok_or_else(|| at.error("nothing left"))
                })?;
            }
            Ok(words)
        };
        let gives = |of: &str| Method { of: of.into(), module: module.into(), file: None };
        match by.as_str() {
            "both" | "job" => {
                let words = made.mac.parse_body_with(words).unwrap();
                let name = words[0].to_string();
                let borrower = Size { fields: 3, borrower: true, ..Size::default() };
                self.types.insert((module.into(), name.clone()), borrower);
                // The way to it, and `pane` or its ways to others of its kind.
                let (from, own) = if by == "both" { ("Rosier", words.len() / 2 - 1) } else { ("Viewer", 1) };
                self.methods.push(gives(from));
                self.methods.extend((0..own).map(|_| gives(&name)));
            }
            "reads_pages" => {
                let words = made.mac.parse_body_with(words).unwrap();
                self.methods.extend(words.iter().map(|name| gives(&name.to_string())));
            }
            "read_through" | "icons" | "actions" | "thread_local" => {}
            _ => panic!("say in tests/type_sizes.rs what {by}! makes in {module}"),
        }
    }

    /// Gives each method to its type. Of several with that name, it is the one nearest to it.
    fn count_methods(&mut self) {
        for method in std::mem::take(&mut self.methods) {
            let near = |module: &str| {
                let same = module.split("::").zip(method.module.split("::")).take_while(|(a, b)| a == b);
                same.count()
            };
            let named = self.types.iter_mut().filter(|((_, name), _)| *name == method.of);
            let Some((_, size)) = named.max_by_key(|((module, _), _)| near(module)) else { continue };
            size.methods += 1;
            size.files.extend(method.file);
        }
    }
}

#[test]
fn no_type_does_everything() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let crates = ["rosier/src/main.rs", "rosier-media/src/lib.rs"].map(|file| Sizes::of_crate(&root.join(file)));
    let mut large = Vec::new();
    let mut borrowed = 0;
    for ((module, name), size) in crates.iter().flat_map(|c| &c.types) {
        let methods = if size.borrower { BORROWER_METHODS } else { METHODS };
        let record = size.record && size.methods <= RECORD_METHODS;
        let fields = if record { RECORD_FIELDS } else { FIELDS };
        borrowed += if size.borrower { size.methods } else { 0 };
        if size.methods > methods || size.fields > fields || size.files.len() > FILES {
            large.push((format!("{module}::{name}"), [size.methods, size.fields, size.files.len()]));
        }
    }
    large.sort_by_key(|(_, [methods, ..])| std::cmp::Reverse(*methods));
    let known = LARGE.map(|(name, size)| (name.to_string(), size));
    assert_eq!(large, known, "methods, fields and files. See LARGE before a number goes up");
    assert_eq!(borrowed, ALL_BORROWERS_METHODS, "the methods of all types that borrow others for a job");

    // The viewer hands its panes to what works on one.
    let whole = |ty: &str| ty != "Pane" && LARGE.iter().any(|(name, _)| name.rsplit("::").next() == Some(ty));
    let free = crates.iter().flat_map(|c| &c.free).filter(|(_, ty)| whole(ty));
    let mut free: Vec<_> = free.map(|(function, ty)| format!("{function}({ty})")).collect();
    free.sort();
    assert_eq!(free, FREE, "functions that change all of a large type");
}
