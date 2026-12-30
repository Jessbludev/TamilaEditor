//! Grafo de build determinista, sin shell ni expansión implícita.
use std::collections::{BTreeMap,BTreeSet}; use std::path::{Path,PathBuf}; use std::process::{Command,Output};
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)] pub enum Target{Desktop,Web,Android}
#[derive(Debug,Clone)] pub struct BuildStep{pub id:String,pub program:PathBuf,pub args:Vec<String>,pub cwd:PathBuf,pub dependencies:Vec<String>,pub targets:BTreeSet<Target>,pub outputs:Vec<PathBuf>}
#[derive(Debug)] pub enum BuildError{DuplicateStep(String),UnknownDependency{step:String,dependency:String},Cycle(String),UnsupportedTarget{step:String,target:Target},Spawn{step:String,source:std::io::Error},Failed{step:String,status:Option<i32>,stdout:String,stderr:String},MissingOutput{step:String,path:PathBuf}}
impl std::fmt::Display for BuildError{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{write!(f,"{self:?}")}} impl std::error::Error for BuildError{}
#[derive(Default)] pub struct BuildGraph{steps:BTreeMap<String,BuildStep>}
impl BuildGraph{
 pub fn add(&mut self,s:BuildStep)->Result<(),BuildError>{if self.steps.contains_key(&s.id){return Err(BuildError::DuplicateStep(s.id))}self.steps.insert(s.id.clone(),s);Ok(())}
 pub fn plan(&self,t:Target)->Result<Vec<&BuildStep>,BuildError>{for s in self.steps.values(){if !s.targets.contains(&t){return Err(BuildError::UnsupportedTarget{step:s.id.clone(),target:t})}for d in &s.dependencies{if !self.steps.contains_key(d){return Err(BuildError::UnknownDependency{step:s.id.clone(),dependency:d.clone()})}}}
 let mut out=Vec::new();let(mut visiting,mut visited)=(BTreeSet::new(),BTreeSet::new());for id in self.steps.keys(){self.visit(id,&mut visiting,&mut visited,&mut out)?}Ok(out)}
 fn visit<'a>(&'a self,id:&str,visiting:&mut BTreeSet<String>,visited:&mut BTreeSet<String>,out:&mut Vec<&'a BuildStep>)->Result<(),BuildError>{if visited.contains(id){return Ok(())}if !visiting.insert(id.into()){return Err(BuildError::Cycle(id.into()))}let s=self.steps.get(id).expect("validated step");for d in &s.dependencies{self.visit(d,visiting,visited,out)?}visiting.remove(id);visited.insert(id.into());out.push(s);Ok(())}
 pub fn execute(&self,t:Target)->Result<Vec<StepResult>,BuildError>{let plan=self.plan(t)?;let mut results=Vec::new();for s in plan{let o=Command::new(&s.program).args(&s.args).current_dir(&s.cwd).output().map_err(|source|BuildError::Spawn{step:s.id.clone(),source})?;let r=decode(s,o)?;for p in &s.outputs{if !s.cwd.join(p).is_file(){return Err(BuildError::MissingOutput{step:s.id.clone(),path:s.cwd.join(p)})}}results.push(r)}Ok(results)}
}
#[derive(Debug,Clone)]pub struct StepResult{pub id:String,pub stdout:String,pub stderr:String}
fn decode(s:&BuildStep,o:Output)->Result<StepResult,BuildError>{let stdout=String::from_utf8_lossy(&o.stdout).into_owned();let stderr=String::from_utf8_lossy(&o.stderr).into_owned();if o.status.success(){Ok(StepResult{id:s.id.clone(),stdout,stderr})}else{Err(BuildError::Failed{step:s.id.clone(),status:o.status.code(),stdout,stderr})}}
pub fn validate_artifact(root:&Path,relative:&Path)->bool{root.join(relative).is_file()}
#[cfg(test)]mod tests{use super::*;fn step(id:&str,deps:&[&str])->BuildStep{BuildStep{id:id.into(),program:"true".into(),args:vec![],cwd:".".into(),dependencies:deps.iter().map(|x|x.to_string()).collect(),targets:[Target::Desktop,Target::Web,Target::Android].into_iter().collect(),outputs:vec![]}}
#[test]fn stable_topological_plan(){let mut g=BuildGraph::default();g.add(step("compile",&["generate"])).unwrap();g.add(step("generate",&[])).unwrap();assert_eq!(g.plan(Target::Web).unwrap().iter().map(|s|s.id.as_str()).collect::<Vec<_>>(),["generate","compile"])}
#[test]fn detects_cycles(){let mut g=BuildGraph::default();g.add(step("a",&["b"])).unwrap();g.add(step("b",&["a"])).unwrap();assert!(matches!(g.plan(Target::Desktop),Err(BuildError::Cycle(_))))}
#[test]fn rejects_unsupported_target(){let mut g=BuildGraph::default();let mut s=step("desktop-only",&[]);s.targets=[Target::Desktop].into_iter().collect();g.add(s).unwrap();assert!(matches!(g.plan(Target::Android),Err(BuildError::UnsupportedTarget{..})))} }
