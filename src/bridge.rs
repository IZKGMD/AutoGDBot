//! Read-only Geode bridge. All datagrams are local; no game input commands.
use crate::{Level,live::{Observation,Forecast}};
use std::{path::PathBuf,io::Read};
pub const PORT:u16=39772;
pub fn export_path()->PathBuf {std::env::temp_dir().join("autogdbot-level.txt")}
pub fn fingerprint(bytes:&[u8])->u64 {
    bytes.iter().fold(0xcbf29ce484222325u64,|h,&b|(h^u64::from(b)).wrapping_mul(0x100000001b3))
}
pub fn load_export()->Result<(Level,u64),String>{
    let file=std::fs::File::open(export_path()).map_err(|e|e.to_string())?;
    let mut bytes=Vec::new();file.take(32*1024*1024+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()>32*1024*1024{return Err("Level too large".into());}
    let raw=std::str::from_utf8(&bytes).map_err(|e|e.to_string())?;
    Ok((Level::from_game_string(raw)?,fingerprint(&bytes)))
}
pub fn observation(line:&str,hash:u64)->Result<Observation,String>{
    let mut parts=line.trim().splitn(3,',');
    if parts.next()!=Some("AGD2")||parts.next().and_then(|v|v.parse::<u64>().ok())!=Some(hash){return Err("Wrong level fingerprint or protocol".into());}
    Observation::parse(&format!("AGD1,{}",parts.next().ok_or("Missing observation")?))
}
/// AGT1 + u64 level hash + u64 session + u32 anchor tick + u8 partial-model flag
/// + u8 path count, each u8 point count followed by (f32 x,f32 y) little endian.
/// At most 8 paths x 40 points, preserving first and last points.
pub fn traces(hash:u64,f:&Forecast,partial:bool)->Vec<u8>{
    let mut out=Vec::with_capacity(2600);
    out.extend_from_slice(b"AGT1");out.extend_from_slice(&hash.to_le_bytes());out.extend_from_slice(&f.anchor.session.to_le_bytes());out.extend_from_slice(&f.anchor.tick.to_le_bytes());out.push(u8::from(partial));
    let paths:Vec<_>=f.snapshot.frontier.iter().filter(|c|!c.trail.is_empty()).take(8).collect();
    out.push(paths.len() as u8);
    for c in paths {
        let n=c.trail.len().min(40);out.push(n as u8);
        for i in 0..n {
            let at=i*(c.trail.len()-1)/(n-1).max(1);let p=c.trail[at];
            out.extend_from_slice(&p.x.to_le_bytes());out.extend_from_slice(&(p.y+90.).to_le_bytes());
        }
    }
    out
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::{Physics,Solver,worker::Snapshot};
    #[test] fn fingerprint_and_protocol(){
        assert_eq!(fingerprint(b"hello"),0xa430d84680aabd0b);
        assert!(observation("AGD2,13,1,2,3,4,5,0",12).is_err());
        let o=observation("AGD2,12,1,2,3,4,5,0",12).unwrap();assert_eq!(o.tick,2);
    }
    #[test] fn world_offset_and_wire_layout(){
        let l=Level::from_game_string("1,8,2,100,3,105;").unwrap();assert_eq!(l.objects[0].p.y,15.);
        let o=observation("AGD2,12,1,2,3,12,0,1",12).unwrap();
        let s=Solver::from_anchor(Physics::default(),64,o.tick,o.body,true);
        let f=Forecast{anchor:o,snapshot:Snapshot::from_solver(&s),complete:false,generation:1,elapsed:std::time::Duration::ZERO};
        let b=traces(12,&f,false);
        assert_eq!(&b[..4],b"AGT1");assert_eq!(&b[24..27],&[0,1,1]);
        assert_eq!(f32::from_le_bytes(b[31..35].try_into().unwrap()),102.);
        assert_eq!(b.len(),35);
    }
}
