//! Grafo de build determinista, sin shell ni expansión implícita.
use std::collections::{BTreeMap,BTreeSet}; use std::path::{Path,PathBuf}; use std::process::{Command,Output,Stdio};
use std::io::Read;
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)] pub enum Target{Desktop,Web,Android}
#[derive(Debug,Clone)] pub struct BuildStep{pub id:String,pub program:PathBuf,pub args:Vec<String>,pub cwd:PathBuf,pub dependencies:Vec<String>,pub targets:BTreeSet<Target>,pub outputs:Vec<PathBuf>}
#[derive(Debug)] pub enum BuildError{DuplicateStep(String),UnknownDependency{step:String,dependency:String},Cycle(String),UnsupportedTarget{step:String,target:Target},Spawn{step:String,source:std::io::Error},Failed{step:String,status:Option<i32>,stdout:String,stderr:String},MissingOutput{step:String,path:PathBuf},Cancelled{step:Option<String>}}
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


/// Eventos incrementales consumibles por el host/UI sin bloquear el frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildEvent {
    StepStarted { id: String, index: usize, total: usize },
    StepOutput { id: String, stream: OutputStream, text: String },
    StepFinished { id: String, status: i32 },
    BuildCancelled { step: Option<String> },
    BuildFinished,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream { Stdout, Stderr }

/// Ejecución cancelable. La cancelación se comprueba entre polls del proceso;
/// stdout/stderr se drenan en hilos dedicados para evitar deadlock por pipes llenos.
/// `emit` debe ser rápido y no bloquear: el host debe usar una cola acotada.
pub fn execute_cancellable<F>(
    graph: &BuildGraph,
    target: Target,
    cancel: Arc<AtomicBool>,
    mut emit: F,
) -> Result<Vec<StepResult>, BuildError>
where F: FnMut(BuildEvent) {
    let plan = graph.plan(target)?;
    let total = plan.len();
    let mut results = Vec::with_capacity(total);
    for (index, step) in plan.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            emit(BuildEvent::BuildCancelled { step: Some(step.id.clone()) });
            return Err(BuildError::Cancelled { step: Some(step.id.clone()) });
        }
        emit(BuildEvent::StepStarted { id: step.id.clone(), index, total });
        let mut child = Command::new(&step.program)
            .args(&step.args)
            .current_dir(&step.cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| BuildError::Spawn { step: step.id.clone(), source })?;
        let stdout = child.stdout.take().expect("stdout piped");
        let stderr = child.stderr.take().expect("stderr piped");
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        let (err_tx, err_rx) = std::sync::mpsc::channel();
        let out_thread = thread::spawn(move || { let mut r=stdout; let mut b=Vec::new(); let _=r.read_to_end(&mut b); let _=out_tx.send(String::from_utf8_lossy(&b).into_owned()); });
        let err_thread = thread::spawn(move || { let mut r=stderr; let mut b=Vec::new(); let _=r.read_to_end(&mut b); let _=err_tx.send(String::from_utf8_lossy(&b).into_owned()); });
        let status = loop {
            if cancel.load(Ordering::Acquire) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                emit(BuildEvent::BuildCancelled { step: Some(step.id.clone()) });
                return Err(BuildError::Cancelled { step: Some(step.id.clone()) });
            }
            if let Some(status) = child.try_wait().map_err(|source| BuildError::Spawn { step: step.id.clone(), source })? { break status; }
            thread::sleep(Duration::from_millis(20));
        };
        let _ = out_thread.join();
        let _ = err_thread.join();
        let stdout = out_rx.recv().unwrap_or_default();
        let stderr = err_rx.recv().unwrap_or_default();
        if !stdout.is_empty() { emit(BuildEvent::StepOutput { id: step.id.clone(), stream: OutputStream::Stdout, text: stdout.clone() }); }
        if !stderr.is_empty() { emit(BuildEvent::StepOutput { id: step.id.clone(), stream: OutputStream::Stderr, text: stderr.clone() }); }
        let code = status.code().unwrap_or(-1);
        if !status.success() {
            return Err(BuildError::Failed { step: step.id.clone(), status: status.code(), stdout, stderr });
        }
        for output in &step.outputs {
            let path = step.cwd.join(output);
            if !path.is_file() { return Err(BuildError::MissingOutput { step: step.id.clone(), path }); }
        }
        emit(BuildEvent::StepFinished { id: step.id.clone(), status: code });
        results.push(StepResult { id: step.id.clone(), stdout, stderr });
    }
    emit(BuildEvent::BuildFinished);
    Ok(results)
}


#[cfg(test)]
mod incremental_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[cfg(unix)]
    fn command_step(id: &str, args: &[&str]) -> BuildStep {
        BuildStep {
            id: id.into(), program: "/bin/sh".into(),
            args: vec!["-c".into(), args.join(" ")], cwd: ".".into(),
            dependencies: vec![],
            targets: [Target::Desktop].into_iter().collect(),
            outputs: vec![],
        }
    }

    #[cfg(unix)]
    #[test]
    fn incremental_execution_emits_events_and_captures_output() {
        let mut graph = BuildGraph::default();
        graph.add(command_step("emit", &["printf hello"])).unwrap();
        let events = std::cell::RefCell::new(Vec::new());
        let result = execute_cancellable(&graph, Target::Desktop, Arc::new(AtomicBool::new(false)), |e| events.borrow_mut().push(e)).unwrap();
        assert_eq!(result[0].stdout, "hello");
        assert!(events.borrow().iter().any(|e| matches!(e, BuildEvent::StepStarted { .. })));
        assert!(events.borrow().iter().any(|e| matches!(e, BuildEvent::BuildFinished)));
    }

    #[cfg(unix)]
    #[test]
    fn cancellation_is_not_reported_as_success() {
        let mut graph = BuildGraph::default();
        graph.add(command_step("wait", &["sleep 2"])).unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        let err = execute_cancellable(&graph, Target::Desktop, cancel, |_| {}).unwrap_err();
        assert!(matches!(err, BuildError::Cancelled { .. }));
    }
}
