//! Resolución de dependencias: elige para cada paquete la versión más alta que satisface TODAS
//! las restricciones acumuladas, con backtracking (DFS) y presupuesto de pasos.
use crate::{Index, Result, StoreError};
use semver::{Version, VersionReq};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use tamila_b3::Hash;
use tamila_manifest::Manifest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement { pub id: String, pub req: VersionReq }
impl Requirement {
    pub fn new(id: &str, req: &str) -> std::result::Result<Self, semver::Error> { Ok(Self { id: id.into(), req: VersionReq::parse(req)? }) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved { pub id: String, pub version: Version, pub package_hash: Hash, pub size: u64 }

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResolveError {
    #[error("paquete desconocido: {0}")]
    UnknownPackage(String),
    #[error("ninguna versión de {id} satisface: {reqs}")]
    NoMatch { id: String, reqs: String },
    #[error("el grafo de dependencias es demasiado complejo")]
    TooComplex,
}

struct Cand { version: Version, manifest: Manifest, package_hash: Hash, size: u64 }
type Constraints = BTreeMap<String, Vec<VersionReq>>;
const STEP_BUDGET: usize = 100_000;

struct Solver<'a> {
    index: &'a Index,
    editor: Option<&'a Version>,
    cache: HashMap<String, Vec<std::rc::Rc<Cand>>>,
    steps: usize,
}

impl Solver<'_> {
    /// Candidatos de un id, de mayor a menor versión (no retirados y compatibles con el editor).
    fn candidates(&mut self, id: &str) -> Result<Vec<std::rc::Rc<Cand>>> {
        if let Some(c) = self.cache.get(id) { return Ok(c.clone()); }
        if !self.index.packages.contains_key(id) { return Err(ResolveError::UnknownPackage(id.into()).into()); }
        let mut out = Vec::new();
        for e in self.index.releases(id).iter().rev().filter(|e| !e.yanked) {
            let manifest = e.signed()?.verify(&[])?;
            if self.editor.is_some_and(|ed| !manifest.supports_editor(ed)) { continue; }
            out.push(std::rc::Rc::new(Cand { version: e.version.clone(), manifest, package_hash: e.package_hash, size: e.size }));
        }
        self.cache.insert(id.into(), out.clone());
        Ok(out)
    }

    fn solve(&mut self, mut queue: VecDeque<(String, VersionReq)>, chosen: BTreeMap<String, std::rc::Rc<Cand>>, mut cons: Constraints) -> Result<BTreeMap<String, std::rc::Rc<Cand>>> {
        self.steps += 1;
        if self.steps > STEP_BUDGET { return Err(ResolveError::TooComplex.into()); }
        let Some((id, req)) = queue.pop_front() else { return Ok(chosen) };
        cons.entry(id.clone()).or_default().push(req);
        let reqs = cons[&id].clone();
        let describe = || reqs.iter().map(|r| r.to_string()).collect::<Vec<_>>().join(", ");

        if let Some(c) = chosen.get(&id) {
            if reqs.iter().all(|r| r.matches(&c.version)) { return self.solve(queue, chosen, cons); }
            return Err(ResolveError::NoMatch { id: id.clone(), reqs: format!("{} (ya se eligió {})", describe(), c.version) }.into());
        }
        let mut last = ResolveError::NoMatch { id: id.clone(), reqs: describe() }.into();
        for cand in self.candidates(&id)?.into_iter().filter(|c| reqs.iter().all(|r| r.matches(&c.version))) {
            let mut ch = chosen.clone();
            ch.insert(id.clone(), cand.clone());
            let mut q = queue.clone();
            q.extend(cand.manifest.dependencies.iter().map(|(d, r)| (d.clone(), r.clone())));
            match self.solve(q, ch, cons.clone()) {
                Ok(sol) => return Ok(sol),
                Err(StoreError::Resolve(ResolveError::TooComplex)) => return Err(ResolveError::TooComplex.into()),
                Err(e @ StoreError::Resolve(_)) => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }
}

/// Devuelve los paquetes a instalar en orden de dependencias (las dependencias primero).
pub fn resolve(index: &Index, roots: &[Requirement], editor: Option<&Version>) -> Result<Vec<Resolved>> {
    let mut s = Solver { index, editor, cache: HashMap::new(), steps: 0 };
    let queue = roots.iter().map(|r| (r.id.clone(), r.req.clone())).collect();
    let sol = s.solve(queue, BTreeMap::new(), BTreeMap::new())?;

    // orden topológico (postorden); tolera ciclos
    fn visit(id: &str, sol: &BTreeMap<String, std::rc::Rc<Cand>>, seen: &mut HashSet<String>, out: &mut Vec<Resolved>) {
        if !seen.insert(id.to_string()) { return; }
        let c = &sol[id];
        for d in c.manifest.dependencies.keys() { visit(d, sol, seen, out); }
        out.push(Resolved { id: id.to_string(), version: c.version.clone(), package_hash: c.package_hash, size: c.size });
    }
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    for r in roots { visit(&r.id, &sol, &mut seen, &mut out); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::release;
    use tamila_sign::SigningKey;

    fn idx(rels: &[(&str, &str, &[(&str, &str)])]) -> Index {
        let sk = SigningKey::from_seed([5; 32]);
        let mut i = Index::new();
        for (id, v, deps) in rels { i.add_release(&release(&sk, id, v, deps, format!("{id}{v}").as_bytes()), 10, &[]).unwrap(); }
        i
    }
    fn req(id: &str, r: &str) -> Requirement { Requirement::new(id, r).unwrap() }
    fn names(v: &[Resolved]) -> Vec<String> { v.iter().map(|r| format!("{}@{}", r.id, r.version)).collect() }

    #[test]
    fn picks_highest_and_orders_deps_first() {
        let i = idx(&[
            ("acme.app", "1.0.0", &[("acme.lib", "^1")]), ("acme.lib", "1.0.0", &[]), ("acme.lib", "1.4.0", &[("acme.util", "*")]),
            ("acme.lib", "2.0.0", &[]), ("acme.util", "0.3.0", &[]),
        ]);
        let r = resolve(&i, &[req("acme.app", "*")], None).unwrap();
        assert_eq!(names(&r), ["acme.util@0.3.0", "acme.lib@1.4.0", "acme.app@1.0.0"]);
    }

    #[test]
    fn backtracks_on_conflict() {
        // app necesita lib ^1 y tool; tool 2.0 exige lib ^2 (conflicto) → debe retroceder a tool 1.0 (lib ^1)
        let i = idx(&[
            ("acme.app", "1.0.0", &[("acme.lib", "^1"), ("acme.tool", "*")]),
            ("acme.tool", "2.0.0", &[("acme.lib", "^2")]), ("acme.tool", "1.0.0", &[("acme.lib", "^1")]),
            ("acme.lib", "1.1.0", &[]), ("acme.lib", "2.0.0", &[]),
        ]);
        assert_eq!(names(&resolve(&i, &[req("acme.app", "*")], None).unwrap()), ["acme.lib@1.1.0", "acme.tool@1.0.0", "acme.app@1.0.0"]);
    }

    #[test]
    fn failures_and_filters() {
        let mut i = idx(&[("acme.a", "1.0.0", &[("acme.b", "^3")]), ("acme.b", "1.0.0", &[]), ("acme.c", "1.0.0", &[]), ("acme.c", "1.1.0", &[])]);
        assert!(matches!(resolve(&i, &[req("acme.a", "*")], None), Err(StoreError::Resolve(ResolveError::NoMatch { .. }))));
        assert!(matches!(resolve(&i, &[req("acme.nope", "*")], None), Err(StoreError::Resolve(ResolveError::UnknownPackage(_)))));
        assert!(resolve(&i, &[req("acme.c", ">=1.1")], None).is_ok());
        // versiones retiradas (yanked) no se eligen
        i.yank("acme.c", &Version::new(1, 1, 0));
        assert_eq!(names(&resolve(&i, &[req("acme.c", "*")], None).unwrap()), ["acme.c@1.0.0"]);
        assert!(resolve(&i, &[req("acme.c", ">=1.1")], None).is_err());
    }

    #[test]
    fn editor_compat_and_cycles() {
        let sk = SigningKey::from_seed([5; 32]);
        let mut i = Index::new();
        let with_req = |v: &str, r: &str| format!("id=\"acme.e\"\nname=\"e\"\nversion=\"{v}\"\nkind=\"plugin\"\nentry=\"p.wasm\"\neditor_req=\"{r}\"\n");
        for (v, r) in [("1.0.0", "<0.3"), ("2.0.0", ">=0.3")] {
            i.add_release(&tamila_manifest::SignedRelease::sign(&with_req(v, r), tamila_b3::hash(v.as_bytes()), &sk).unwrap(), 1, &[]).unwrap();
        }
        let pick = |ed: Version| names(&resolve(&i, &[req("acme.e", "*")], Some(&ed)).unwrap());
        assert_eq!(pick(Version::new(0, 2, 0)), ["acme.e@1.0.0"]);
        assert_eq!(pick(Version::new(0, 3, 1)), ["acme.e@2.0.0"]);
        // ciclo a <-> b: termina y devuelve ambos
        let c = idx(&[("acme.a", "1.0.0", &[("acme.b", "*")]), ("acme.b", "1.0.0", &[("acme.a", "*")])]);
        assert_eq!(resolve(&c, &[req("acme.a", "*")], None).unwrap().len(), 2);
    }
}
