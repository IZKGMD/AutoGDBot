//! Bounded rolling-horizon prediction from observed Cube states.
use crate::{Body,Level,Physics,Point,Solver,Status,worker::Snapshot};
use std::{net::UdpSocket,sync::{Arc,Mutex,Condvar,atomic::{AtomicU64,Ordering}},thread,time::{Duration,Instant}};

#[derive(Clone,Copy,Debug)]
pub struct Observation {pub session:u64,pub tick:u32,pub body:Body}
impl Observation {
    /// ASCII: AGD1,session,tick,x,y,vy,grounded (0/1); local units, 240 Hz.
    pub fn parse(line:&str)->Result<Self,String> {
        let v:Vec<_>=line.trim().split(',').collect();
        if v.len()!=7 || v[0]!="AGD1" {return Err("Expected AGD1,session,tick,x,y,vy,grounded".into());}
        let num=|i:usize|->Result<f32,String>{
            let n=v[i].parse::<f32>().map_err(|_|"Invalid coordinate")?;
            if !n.is_finite() || n.abs()>1_000_000. {return Err("Coordinate outside range".into());} Ok(n)
        };
        let session=v[1].parse().map_err(|_|"Invalid session")?;
        let tick=v[2].parse::<u32>().map_err(|_|"Invalid tick")?;
        if tick>u32::MAX-4096 {return Err("Tick outside range".into());}
        let grounded=match v[6] {"0"=>false,"1"=>true,_=>return Err("Invalid grounded flag".into())};
        Ok(Self{session,tick,body:Body{p:Point{x:num(3)?,y:num(4)?},vy:num(5)?,grounded}})
    }
}
pub struct Feed {socket:UdpSocket,last:Option<Observation>,hash:Option<u64>}
impl Feed {
    pub fn bind()->std::io::Result<Self>{
        Self::bind_with_hash(None)
    }
    pub fn bind_with_hash(hash:Option<u64>)->std::io::Result<Self>{
        let socket=UdpSocket::bind("127.0.0.1:39771")?;
        socket.set_nonblocking(true)?;Ok(Self{socket,last:None,hash})
    }
    pub fn publish(&self,f:&Forecast,partial:bool){
        if let Some(hash)=self.hash{
            let _=self.socket.send_to(&crate::bridge::traces(hash,f,partial),("127.0.0.1",crate::bridge::PORT));
        }
    }
    pub fn poll(&mut self)->Option<Observation>{
        let mut buf=[0u8;256];let mut newest=None;
        // Bound time spent in the GUI even if a local sender floods the socket.
        for _ in 0..128 {
            match self.socket.recv(&mut buf){
                Ok(n)=>{if n==buf.len(){continue;}
                    if let Ok(o)=std::str::from_utf8(&buf[..n]).map_err(|_|()).and_then(|s|match self.hash{Some(hash)=>crate::bridge::observation(s,hash),None=>Observation::parse(s)}.map_err(|_|())) {
                        if self.last.is_none_or(|p|o.session>p.session||(o.session==p.session&&o.tick>p.tick)){self.last=Some(o);newest=Some(o);}
                    }
                }
                Err(_)=>break,
            }
        }
        newest
    }
}
#[derive(Clone,Copy)]
struct Job {generation:u64,anchor:Observation,horizon:u32,width:usize,physics:Physics}
pub struct Forecast {pub anchor:Observation,pub snapshot:Snapshot,pub complete:bool,pub generation:u64,pub elapsed:Duration}
struct Shared {
    job:Mutex<Option<Job>>, wake:Condvar, generation:AtomicU64,
    result:Mutex<Option<Forecast>>, stop:std::sync::atomic::AtomicBool,
}
pub struct Predictor {shared:Arc<Shared>}
impl Predictor {
    pub fn new(level:Arc<Level>)->Self {
        let shared=Arc::new(Shared{job:Mutex::new(None),wake:Condvar::new(),generation:AtomicU64::new(0),result:Mutex::new(None),stop:std::sync::atomic::AtomicBool::new(false)});
        let s=shared.clone();
        thread::spawn(move||loop{
            let job={
                let mut pending=s.job.lock().unwrap();
                while pending.is_none()&&!s.stop.load(Ordering::Acquire){pending=s.wake.wait(pending).unwrap();}
                if s.stop.load(Ordering::Acquire){return;}
                pending.take().unwrap()
            };
            let started=Instant::now();
            let mut last_publish=started;
            let mut solver=Solver::from_anchor(job.physics,job.width,job.anchor.tick,job.anchor.body,true);
            loop {
                if s.stop.load(Ordering::Acquire)||s.generation.load(Ordering::Acquire)!=job.generation {break;}
                let done=solver.status!=Status::Searching||solver.tick-job.anchor.tick>=job.horizon;
                if done||last_publish.elapsed()>=Duration::from_millis(16) {
                    let forecast=Forecast{anchor:job.anchor,snapshot:Snapshot::from_solver(&solver),complete:done,generation:job.generation,elapsed:started.elapsed()};
                    let mut result=s.result.lock().unwrap();
                    if s.generation.load(Ordering::Acquire)==job.generation {*result=Some(forecast);}
                    last_publish=Instant::now();
                }
                if done {break;}
                solver.advance(&level);
            }
        });
        Self{shared}
    }
    pub fn submit(&self,anchor:Observation,physics:Physics,horizon:u32,width:usize)->u64 {
        let mut job=self.shared.job.lock().unwrap();
        let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;
        *self.shared.result.lock().unwrap()=None;
        *job=Some(Job{generation,anchor,physics,horizon:horizon.clamp(1,1200),width:width.clamp(1,4096)});
        self.shared.wake.notify_one();generation
    }
    pub fn poll(&self)->Option<Forecast>{
        self.shared.result.lock().unwrap().take().filter(|r|r.generation==self.shared.generation.load(Ordering::Acquire))
    }
}
impl Drop for Predictor {
    fn drop(&mut self){
        let _job=self.shared.job.lock().unwrap();
        self.shared.stop.store(true,Ordering::Release);
        self.shared.wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn rejects_bad_telemetry() {
        for s in ["AGD1,1,1,NaN,12,0,1","AGD1,1,1,0,12,0,2","AGD2,1,1,0,12,0,1","AGD1,1,4294967295,0,12,0,1"] {assert!(Observation::parse(s).is_err());}
        let o=Observation::parse("AGD1,42,99,10,12,0,1").unwrap();assert_eq!(o.tick,99);assert!(o.body.grounded);
    }
    #[test] fn anchored_search_preserves_absolute_ticks() {
        let level=Level::parse("1,8,2,900,3,15;").unwrap();
        let physics=Physics::default();let body=Body{p:Point{x:300.,y:12.},vy:0.,grounded:true};
        let mut s=Solver::from_anchor(physics,64,1000,body,true);
        s.advance(&level);assert_eq!(s.tick,1001);assert!(s.frontier.iter().any(|c|c.jumps.as_slice()==[1000]));assert!(s.x()>300.);
    }
    #[test] fn newest_job_wins_and_horizon_is_bounded() {
        let p=Predictor::new(Arc::new(Level::parse("1,8,2,900,3,15;").unwrap()));
        let mut o=Observation::parse("AGD1,1,100,10,12,0,1").unwrap();
        p.submit(o,Physics::default(),1200,256);
        o.tick=110;o.body.p.x=20.;
        let id=p.submit(o,Physics::default(),12,64);
        let deadline=Instant::now()+Duration::from_secs(10);
        loop {
            if let Some(f)=p.poll(){assert_eq!(f.generation,id);assert_eq!(f.anchor.tick,110);if f.complete{assert_eq!(f.snapshot.tick,122);break;}}
            assert!(Instant::now()<deadline);thread::sleep(Duration::from_millis(1));
        }
    }
}
