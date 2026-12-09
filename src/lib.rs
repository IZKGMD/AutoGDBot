use std::{collections::{BTreeMap, HashSet, VecDeque}, io::Read, sync::Arc};
use rayon::prelude::*;
pub mod worker;
pub mod live;
pub mod bot;
pub mod bridge;
use base64::{engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD, STANDARD, STANDARD_NO_PAD}, Engine};

pub const HZ: u32 = 240;
const DT: f32 = 1.0 / HZ as f32;
const TRAIL: usize = 180;
const MAX_TICKS: u32 = HZ * 600;
const MAX_INPUT: usize = 32 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Default)]
pub struct Point { pub x: f32, pub y: f32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Block, Spike, Unsupported }
#[derive(Clone, Debug)]
pub struct Object { pub id: u32, pub p: Point, pub kind: Kind, pub rotation: f32, pub scale: f32 }
impl Object {
    pub fn triangle(&self) -> [Point; 3] {
        let a = -self.rotation.to_radians();
        let (s,c) = a.sin_cos();
        [(-15., -15.), (15., -15.), (0., 15.)].map(|(x,y)| Point { x: self.p.x + (x*c-y*s)*self.scale, y: self.p.y+(x*s+y*c)*self.scale })
    }
}
#[derive(Clone, Debug)]
pub struct Level { pub objects: Vec<Object>, pub unknown: BTreeMap<u32, usize>, pub warnings: Vec<String>, pub finish: f32, max_radius: f32 }
fn decode(text: &str) -> Result<String, String> {
    let t = text.trim().trim_start_matches('\u{feff}').trim();
    if t.len() > MAX_INPUT { return Err("Input is too large".into()); }
    if t.contains(',') { return Ok(t.into()); }
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = URL_SAFE.decode(&t).or_else(|_| URL_SAFE_NO_PAD.decode(&t)).or_else(|_| STANDARD.decode(&t)).or_else(|_| STANDARD_NO_PAD.decode(&t)).map_err(|_| "Expected a raw GD level string or base64-compressed string")?;
    fn inflate(r: impl Read) -> Result<String, String> {
        let mut out = Vec::new();
        r.take(MAX_INPUT as u64 + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
        if out.len() > MAX_INPUT { return Err("Decoded level is too large".into()); }
        String::from_utf8(out).map_err(|e| e.to_string())
    }
    inflate(flate2::read::GzDecoder::new(bytes.as_slice())).or_else(|_| inflate(flate2::read::ZlibDecoder::new(bytes.as_slice())))
}
fn pairs(s: &str) -> BTreeMap<&str,&str> {
    let mut it = s.split(','); let mut m = BTreeMap::new();
    while let (Some(k),Some(v)) = (it.next(),it.next()) { m.insert(k.trim(),v.trim()); }
    m
}
impl Level {
    pub fn parse(text: &str) -> Result<Self,String> {
        let raw = decode(text)?;
        let mut objects = Vec::new(); let mut unknown = BTreeMap::new(); let mut warnings = Vec::new();
        for (i,s) in raw.split(';').enumerate() {
            let s=s.trim(); if s.is_empty() { continue; }
            let fields=pairs(s);
            if i==0 && !fields.contains_key("1") && fields.keys().any(|k| k.starts_with("kA")) {
                for key in ["kA2","kA3","kA4","kA8","kA9","kA10","kA13"] {
                    if let Some(v)=fields.get(key) { if *v!="0" && *v!="" { warnings.push(format!("Unsupported or unverified start setting {key}={v}")); } }
                }
                continue;
            }
            if s.split(',').count()%2 != 0 { return Err(format!("Odd property count at object {}",i+1)); }
            let id: u32 = fields.get("1").ok_or_else(|| format!("Missing ID at record {}",i+1))?.parse().map_err(|_| "Invalid object ID")?;
            let number = |k:&str, default:Option<f32>| -> Result<f32,String> {
                let v=match fields.get(k) { Some(v)=>v.parse::<f32>().map_err(|_|format!("Invalid property {k} at object {}",i+1))?, None=>default.ok_or_else(||format!("Missing property {k} at object {}",i+1))? };
                if !v.is_finite() || v.abs()>1_000_000. { return Err(format!("Out of range property {k}")); } Ok(v)
            };
            let p=Point{x:number("2",None)?,y:number("3",None)?};
            let mut rotation=number("6",Some(0.))?;
            let scale=number("32",Some(1.))?;
            if !(0.05..=10.).contains(&scale) { return Err("Scale outside supported range 0.05..10".into()); }
            let mut kind=match id {1..=7=>Kind::Block, 8=>Kind::Spike, _=>Kind::Unsupported};
            if kind==Kind::Block && (rotation/90.-(rotation/90.).round()).abs()>0.0001 { kind=Kind::Unsupported; }
            if fields.get("5")==Some(&"1") && kind==Kind::Spike { rotation+=180.; }
            if kind==Kind::Unsupported { *unknown.entry(id).or_insert(0)+=1; }
            if objects.len()>=200_000 { return Err("Object limit exceeded (200000)".into()); }
            objects.push(Object{id,p,kind,rotation,scale});
        }
        if objects.is_empty() { return Err("No level objects found".into()); }
        objects.sort_by(|a,b| a.p.x.total_cmp(&b.p.x));
        let finish=objects.last().unwrap().p.x.max(0.)+180.;
        let max_radius=objects.iter().map(|o|o.scale*22.).fold(22.,f32::max);
        Ok(Self{objects,unknown,warnings,finish,max_radius})
    }
    pub fn nearby(&self,x1:f32,x2:f32)-> &[Object] {
        let lo=self.objects.partition_point(|o|o.p.x<x1-self.max_radius);
        let hi=self.objects.partition_point(|o|o.p.x<=x2+self.max_radius);
        &self.objects[lo..hi]
    }
    /// GD world coordinates use a floor at y=90; our model uses y=0.
    pub fn from_game_string(raw:&str)->Result<Self,String>{
        let mut l=Self::parse(raw)?;
        for o in &mut l.objects{o.p.y-=90.;}
        Ok(l)
    }
    pub fn demo()->Self { Self::parse(include_str!("../examples/demo.txt")).unwrap() }
    pub fn incomplete(&self)->bool { !self.unknown.is_empty() || !self.warnings.is_empty() }
}
#[derive(Clone, Copy, Debug)]
pub struct Physics { pub speed:f32, pub gravity:f32, pub jump:f32, pub half:f32 }
impl Default for Physics { fn default()->Self { Self{speed:312.,gravity:2400.,jump:580.,half:12.} } }
#[derive(Clone, Copy, Debug)]
pub struct Body { pub p:Point, pub vy:f32, pub grounded:bool }
impl Body { pub fn start(p:Physics)->Self { Self{p:Point{x:0.,y:p.half},vy:0.,grounded:true} } }
fn spike_hit(p:Point,h:f32,t:[Point;3])->bool {
    // Separating-axis test between a triangle and an axis-aligned player box.
    let mut axes=[(1.,0.),(0.,1.),(0.,0.),(0.,0.),(0.,0.)];
    for i in 0..3 { let a=t[i];let b=t[(i+1)%3];axes[i+2]=(-(b.y-a.y),b.x-a.x); }
    for (x,y) in axes {
        let center=p.x*x+p.y*y;let r=h*(x.abs()+y.abs());
        let (mut lo,mut hi)=(f32::INFINITY,f32::NEG_INFINITY);
        for v in t { let q=v.x*x+v.y*y;lo=lo.min(q);hi=hi.max(q); }
        if center+r<lo || center-r>hi { return false; }
    } true
}
pub fn step(level:&Level,ph:Physics,old:Body,jump:bool)->Result<Body,Point> {
    let mut vy=if jump && old.grounded {ph.jump} else {old.vy};
    vy-=ph.gravity*DT;
    let p=Point{x:old.p.x+ph.speed*DT,y:old.p.y+vy*DT};
    let h=ph.half; let mut b=Body{p,vy,grounded:false};
    let nearby=level.nearby(old.p.x-h,p.x+h);
    // Resolve the highest crossed floor before testing lateral overlaps.
    let mut floor=0.0_f32;
    if vy<=0. {
        for o in nearby.iter().filter(|o|o.kind==Kind::Block) {
            let r=15.*o.scale; let top=o.p.y+r;
            if old.p.y-h>=top-0.01 && p.y-h<=top {
                let fall=old.p.y-p.y;
                let t=if fall>0. {((old.p.y-h-top)/fall).clamp(0.,1.)} else {0.};
                let cross_x=old.p.x+(p.x-old.p.x)*t;
                if (cross_x-o.p.x).abs()<r+h && (p.x-o.p.x).abs()<r+h {floor=floor.max(top);}
            }
        }
        if p.y-h<=floor { b.p.y=floor+h;b.vy=0.;b.grounded=true; }
    }
    for o in nearby {
        let r=15.*o.scale;
        match o.kind {
            Kind::Block if (b.p.x-o.p.x).abs()<r+h-0.001 && (b.p.y-o.p.y).abs()<r+h-0.001 => return Err(b.p),
            Kind::Spike if spike_hit(b.p,h,o.triangle()) => return Err(b.p),
            _=>{}
        }
    }
    Ok(b)
}
#[derive(Clone)]
pub struct Candidate { pub body:Body, pub jumps:Arc<Vec<u32>>, pub trail:VecDeque<Point> }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Status { Searching, Found, Exhausted, Limit }
pub struct Solver {
    pub tick:u32,pub checked:u64,pub crashes:u64,pub pruned:u64,pub frontier:Vec<Candidate>,pub dead:VecDeque<VecDeque<Point>>,pub status:Status,
    pub width:usize,pub physics:Physics,pub solution:Option<Vec<u32>>,
    anchor_tick:u32, quantized:bool,
}
impl Solver {
    pub fn new(physics:Physics,width:usize)->Self {
        Self::from_anchor(physics,width,0,Body::start(physics),false)
    }
    pub fn from_anchor(physics:Physics,width:usize,tick:u32,b:Body,quantized:bool)->Self {
        Self{tick,checked:0,crashes:0,pruned:0,frontier:vec![Candidate{body:b,jumps:Arc::new(vec![]),trail:VecDeque::from([b.p])}],dead:VecDeque::new(),status:Status::Searching,width:width.max(1),physics,solution:None,anchor_tick:tick,quantized}
    }
    pub fn advance(&mut self,level:&Level) {
        if self.status!=Status::Searching {return;}
        if self.tick==u32::MAX || self.tick.saturating_sub(self.anchor_tick)>=MAX_TICKS {self.status=Status::Limit;return;}
        let old=std::mem::take(&mut self.frontier);
        let tick=self.tick;
        let physics=self.physics;
        // Indexed parallel collection preserves candidate ordering across worker counts.
        let evaluate=|c:Candidate| {
            let branch=c.body.grounded.then(||c.clone());
            let mut outcomes=Vec::with_capacity(if branch.is_some(){2}else{1});
            for (mut c,jump) in std::iter::once((c,false)).chain(branch.into_iter().map(|c|(c,true))) {
                if jump {Arc::make_mut(&mut c.jumps).push(tick);}
                match step(level,physics,c.body,jump) {
                    Ok(b)=>{c.body=b;push(&mut c.trail,b.p);outcomes.push(Ok(c));}
                    Err(p)=>{push(&mut c.trail,p);outcomes.push(Err(c.trail));}
                }
            }
            outcomes
        };
        let outcomes:Vec<_>=if old.len()>=256 {
            old.into_par_iter().with_min_len(64).map(evaluate).collect()
        } else {
            old.into_iter().map(evaluate).collect()
        };
        let mut next=Vec::new();
        for outcome in outcomes.into_iter().flatten() {
            self.checked+=1;
            match outcome {
                Ok(c)=>next.push(c),
                Err(trail)=>{self.crashes+=1;if self.dead.len()>=48 {self.dead.pop_front();}self.dead.push_back(trail);}
            }
        }
        self.tick+=1;
        // Deterministic preference: fewest jump inputs, then a lower state.
        next.sort_by(|a,b|a.jumps.len().cmp(&b.jumps.len()).then_with(||a.body.p.y.total_cmp(&b.body.p.y)).then_with(||a.body.vy.total_cmp(&b.body.vy)));
        let mut seen=HashSet::new(); let before=next.len();
        // All states in a layer share x; exact float bits preserve distinct vertical states.
        if self.quantized {
            // Keep actual states intact; only the lookup key is quantized.
            next.retain(|c|seen.insert(((c.body.p.y*4.).round().to_bits(),(c.body.vy*0.25).round().to_bits(),c.body.grounded)));
        } else {
            next.retain(|c|seen.insert((c.body.p.y.to_bits(),c.body.vy.to_bits(),c.body.grounded)));
        }
        next.truncate(self.width);self.pruned+=(before-next.len()) as u64;
        if let Some(best)=next.first() {
            if best.body.p.x>=level.finish {self.solution=Some(best.jumps.as_ref().clone());self.status=Status::Found;}
        } else {self.status=Status::Exhausted;}
        self.frontier=next;
    }
    pub fn x(&self)->f32 { self.frontier.first().map(|c|c.body.p.x).unwrap_or(self.tick as f32*self.physics.speed*DT) }
}
fn push(t:&mut VecDeque<Point>,p:Point) { if t.len()>=TRAIL {t.pop_front();} t.push_back(p); }
pub fn replay(level:&Level,ph:Physics,jumps:&[u32],ticks:u32)->Result<Vec<Point>,String> {
    if ticks>MAX_TICKS || jumps.last().is_some_and(|&j|j>=ticks) || jumps.windows(2).any(|w|w[0]>=w[1]) {
        return Err("Replay inputs must be strictly increasing and within the simulated ticks".into());
    }
    let mut b=Body::start(ph);let mut out=vec![b.p];let mut j=0;
    for tick in 0..ticks.min(MAX_TICKS) {
        let jump=jumps.get(j)==Some(&tick);if jump {j+=1;if !b.grounded {return Err(format!("Invalid jump at tick {tick}"));}}
        b=step(level,ph,b,jump).map_err(|_|format!("Collision at tick {tick}"))?;out.push(b.p);
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn parser_and_sorted() { let l=Level::parse("kA2,0;1,8,2,300,3,15;1,1,2,150,3,15;").unwrap();assert_eq!(l.objects[0].id,1);assert!(!l.incomplete()); }
    #[test] fn unknown_visible() {let l=Level::parse("1,13,2,100,3,15;").unwrap();assert!(l.incomplete());assert_eq!(l.unknown[&13],1);}
    #[test] fn malformed_rejected() {assert!(Level::parse("1,8,2,NaN,3,15;").is_err());assert!(Level::parse("1,8,2,10,3;").is_err());}
    #[test] fn collision_and_jump() {let l=Level::parse("1,8,2,150,3,15;").unwrap();let ph=Physics::default();assert!(replay(&l,ph,&[],240).is_err());assert!(replay(&l,ph,&[65],240).is_ok());}
    #[test] fn solve_demo_replay() {let l=Level::demo();let mut s=Solver::new(Physics::default(),512);while s.status==Status::Searching {s.advance(&l);}assert_eq!(s.status,Status::Found);let p=replay(&l,s.physics,s.solution.as_ref().unwrap(),s.tick).unwrap();assert!(p.last().unwrap().x>=l.finish);}
    #[test] fn impossible_wall() {let raw=(0..12).map(|i|format!("1,1,2,150,3,{};",15+i*30)).collect::<String>();let l=Level::parse(&raw).unwrap();let mut s=Solver::new(Physics::default(),512);while s.status==Status::Searching {s.advance(&l);}assert_eq!(s.status,Status::Exhausted);}
    #[test] fn replay_rejects_invalid_timing() {
        let l=Level::demo();let p=Physics::default();
        for jumps in [&[1,1][..],&[2,1][..],&[10][..]] {assert!(replay(&l,p,jumps,10).is_err());}
    }
    #[test] fn landing_at_crossing_not_at_end_of_tick() {
        let l=Level::parse("1,1,2,100,3,15;").unwrap();
        let p=Physics{speed:480.,gravity:2400.,jump:580.,half:12.};
        let b=Body{p:Point{x:72.,y:42.1},vy:-100.,grounded:false};
        assert!(step(&l,p,b,false).is_err());
        let b=Body{p:Point{x:90.,y:42.1},vy:-100.,grounded:false};
        let landed=step(&l,p,b,false).unwrap();
        assert!(landed.grounded);assert_eq!(landed.p.y,42.);
    }
    #[test] fn parallel_search_deterministic() {
        let l=Level::demo();
        let run=|threads| rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(||{
            let mut s=Solver::new(Physics::default(),512);
            while s.status==Status::Searching {s.advance(&l);}
            (s.status,s.tick,s.checked,s.crashes,s.pruned,s.solution)
        });
        let single=run(1);assert_eq!(single.0,Status::Found);assert_eq!(single,run(4));
    }
    #[test] fn gzip_import() {use std::io::Write;let mut e=flate2::write::GzEncoder::new(Vec::new(),flate2::Compression::default());e.write_all(b"1,8,2,150,3,15;").unwrap();let encoded=URL_SAFE_NO_PAD.encode(e.finish().unwrap());assert_eq!(Level::parse(&encoded).unwrap().objects[0].id,8);}
}
