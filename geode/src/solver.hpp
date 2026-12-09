#pragma once
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <limits>
#include <unordered_set>
#include <vector>
#include <atomic>

namespace agd {
struct Point {float x=0,y=105;};
struct Box {float l,b,r,t; bool hazard;};
struct World {std::vector<Box> boxes; bool partial=false;float limit=std::numeric_limits<float>::infinity();};
struct Body {Point p; float vy=0; bool ground=true;};
struct Physics {float dx=1.29825044f, gravity=0.054f, jump=2.795f, half=15.f, floor=90.f;};
struct Path {std::vector<Body> states;std::vector<uint8_t> inputs;};
struct Forecast {uint64_t session=0;uint32_t anchor=0;bool partial=false;unsigned depth=0,checked=0;std::vector<Path> paths;};
inline bool step(const World& world, Physics ph, Body old, bool jump, Body& next){
    next=old;
    if(jump&&old.ground)next.vy=ph.jump;
    if(!(jump&&old.ground))next.vy=std::max(-3.75f,next.vy-ph.gravity);next.p.x+=ph.dx;next.p.y+=next.vy;next.ground=false;
    if(next.p.x+ph.half>=world.limit)return false;
    float floor=ph.floor;
    if(next.vy<=0){
        for(const auto& b:world.boxes){
            if(b.hazard||old.p.y-ph.half<b.t-.01f||next.p.y-ph.half>b.t)continue;
            float fall=old.p.y-next.p.y;
            float a=fall>0?std::clamp((old.p.y-ph.half-b.t)/fall,0.f,1.f):0.f;
            float x=old.p.x+(next.p.x-old.p.x)*a;
            if(x+ph.half>b.l&&x-ph.half<b.r&&next.p.x+ph.half>b.l&&next.p.x-ph.half<b.r)floor=std::max(floor,b.t);
        }
        if(next.p.y-ph.half<=floor){next.p.y=floor+ph.half;next.vy=0;next.ground=true;}
    }
    for(const auto& b:world.boxes){
        if(next.p.x+ph.half>b.l+.001f&&next.p.x-ph.half<b.r-.001f&&next.p.y+ph.half>b.b+.001f&&next.p.y-ph.half<b.t-.001f)return false;
    }
    return true;
}
inline uint64_t key(Body b){
    auto y=static_cast<uint32_t>(std::lround(b.p.y*4.f));
    auto v=static_cast<uint32_t>(std::lround(b.vy*64.f));
    return (uint64_t(y)<<32)|(uint64_t(v&0x7fffffff)<<1)|uint64_t(b.ground);
}
inline Forecast solve(const World& world,Physics ph,Body start,uint64_t session,uint32_t tick,
    unsigned horizon=240,unsigned width=192,unsigned budgetMs=30,const std::atomic<uint64_t>* generation=nullptr,uint64_t expected=0){
    struct Node {Body body;unsigned parent,jumps;bool jump;};
    Forecast f;f.session=session;f.anchor=tick;f.partial=world.partial;
    horizon=std::clamp(horizon,1u,480u);width=std::clamp(width,1u,512u);
    std::vector<Node> arena;arena.reserve((horizon+1)*width);arena.push_back({start,0,0,false});
    std::vector<unsigned> current{0}, next;std::vector<Node> candidates;
    auto deadline=std::chrono::steady_clock::now()+std::chrono::milliseconds(budgetMs);
    for(unsigned depth=0;depth<horizon;++depth){
        if(generation&&generation->load(std::memory_order_relaxed)!=expected)return f;
        if(depth&&std::chrono::steady_clock::now()>=deadline)break;
        candidates.clear();
        for(unsigned id:current){
            const auto& n=arena[id];
            for(unsigned j=0;j<=(n.body.ground?1u:0u);++j){
                Body b;++f.checked;
                if(step(world,ph,n.body,j!=0,b))candidates.push_back({b,id,n.jumps+j,j!=0});
            }
        }
        if(candidates.empty())break;
        std::stable_sort(candidates.begin(),candidates.end(),[](const Node& a,const Node& b){return a.jumps<b.jumps;});
        std::unordered_set<uint64_t> seen;next.clear();
        for(const auto& n:candidates){
            if(!seen.insert(key(n.body)).second)continue;
            next.push_back(static_cast<unsigned>(arena.size()));arena.push_back(n);
            if(next.size()>=width)break;
        }
        current.swap(next);++f.depth;
    }
    for(unsigned i=0;i<current.size()&&f.paths.size()<8;i+=std::max(1u,static_cast<unsigned>(current.size()/8))){
        Path path;unsigned id=current[i];
        while(id){const auto& n=arena[id];path.states.push_back(n.body);path.inputs.push_back(n.jump);id=n.parent;}
        path.states.push_back(start);std::reverse(path.states.begin(),path.states.end());std::reverse(path.inputs.begin(),path.inputs.end());f.paths.push_back(std::move(path));
    }
    return f;
}
// A candidate is executable only at the actual observed tick and state.
enum class Action { Wait, Coast, Jump, Diverged };
inline Action action(const Forecast& f,uint64_t session,uint32_t tick,const Body& b){
    if(f.session!=session||tick<f.anchor||f.paths.empty())return Action::Wait;
    const auto& p=f.paths.front();const size_t i=tick-f.anchor;
    if(i>=p.inputs.size()||i>=p.states.size())return Action::Wait;
    const auto& a=p.states[i];
    if(std::abs(a.p.x-b.p.x)>1.5f||std::abs(a.p.y-b.p.y)>2.f||std::abs(a.vy-b.vy)>.25f||a.ground!=b.ground)return Action::Diverged;
    if(p.inputs[i]&&!b.ground)return Action::Diverged;
    return p.inputs[i]?Action::Jump:Action::Coast;
}
inline bool compatible(const Body& a,const Body& b){
    return std::abs(a.p.x-b.p.x)<2.f&&std::abs(a.p.y-b.p.y)<2.f&&std::abs(a.vy-b.vy)<.2f&&a.ground==b.ground;
}
}
