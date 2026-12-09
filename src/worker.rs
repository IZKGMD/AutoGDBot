//! Bounded background solver; only sampled render data crosses to the UI.
use std::{collections::VecDeque,sync::{Arc,mpsc::{self,Receiver,SyncSender,TryRecvError}},thread,time::{Duration,Instant}};
use crate::{Candidate,Level,Physics,Point,Solver,Status,replay};

pub struct Snapshot {
    pub tick:u32,pub checked:u64,pub crashes:u64,pub pruned:u64,
    pub frontier:Vec<Candidate>,pub live_count:usize,pub dead:VecDeque<VecDeque<Point>>,
    pub status:Status,pub physics:Physics,pub solution:Option<Vec<u32>>,x:f32,
}
impl Snapshot {
    pub fn from_solver(s:&Solver)->Self {
        let stride=s.frontier.len().div_ceil(32).max(1);
        Self{tick:s.tick,checked:s.checked,crashes:s.crashes,pruned:s.pruned,
            frontier:s.frontier.iter().step_by(stride).take(32).cloned().collect(),
            live_count:s.frontier.len(),dead:s.dead.clone(),status:s.status,physics:s.physics,
            solution:s.solution.clone(),x:s.x()}
    }
    pub fn x(&self)->f32 {self.x}
}
pub struct Update {
    pub snapshot:Snapshot,
    pub route:Option<Result<Vec<Point>,String>>,
}
pub struct Worker {
    commands:SyncSender<usize>,
    updates:Receiver<Update>,
    pending:bool,
}
impl Worker {
    pub fn new(level:Arc<Level>,physics:Physics,width:usize)->(Self,Snapshot) {
        let mut solver=Solver::new(physics,width);
        let initial=Snapshot::from_solver(&solver);
        let (commands,rx)=mpsc::sync_channel::<usize>(1);
        let (tx,updates)=mpsc::sync_channel(1);
        thread::spawn(move || {
            while let Ok(ticks)=rx.recv() {
                let start=Instant::now();
                for _ in 0..ticks.clamp(1,512) {
                    if solver.status!=Status::Searching {break;}
                    solver.advance(&level);
                    if start.elapsed()>=Duration::from_millis(10) {break;}
                }
                let route=if solver.status==Status::Found {
                    Some(replay(&level,solver.physics,solver.solution.as_deref().unwrap_or(&[]),solver.tick))
                } else {None};
                if tx.send(Update{snapshot:Snapshot::from_solver(&solver),route}).is_err(){break;}
            }
        });
        (Self{commands,updates,pending:false},initial)
    }
    pub fn pending(&self)->bool {self.pending}
    pub fn request(&mut self,ticks:usize)->Result<(),String> {
        if self.pending {return Ok(());}
        self.commands.try_send(ticks).map_err(|e|e.to_string())?;
        self.pending=true;Ok(())
    }
    pub fn poll(&mut self)->Result<Option<Update>,String> {
        match self.updates.try_recv() {
            Ok(update)=>{self.pending=false;Ok(Some(update))},
            Err(TryRecvError::Empty)=>Ok(None),
            Err(TryRecvError::Disconnected)=>{self.pending=false;Err("Solver worker disconnected".into())},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn step_and_snapshot() {
        let (mut w,initial)=Worker::new(Arc::new(Level::demo()),Physics::default(),512);
        assert_eq!(initial.tick,0);
        w.request(1).unwrap();w.request(100).unwrap();
        let u=w.updates.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(u.snapshot.tick,1);
        assert!(u.snapshot.frontier.len()<=32);
        assert!(u.snapshot.live_count>=u.snapshot.frontier.len());
    }
    #[test] fn worker_solves_demo() {
        let (mut w,mut snap)=Worker::new(Arc::new(Level::demo()),Physics::default(),512);
        let mut route=None;
        while snap.status==Status::Searching {
            w.request(512).unwrap();
            let u=w.updates.recv_timeout(Duration::from_secs(10)).unwrap();
            w.pending=false;snap=u.snapshot;route=u.route;
        }
        assert_eq!(snap.status,Status::Found);
        assert!(route.unwrap().unwrap().last().unwrap().x>=Level::demo().finish);
    }
}
