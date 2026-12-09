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
// Stereo Madness 1x calibration: two attempts, eight observed airborne ticks.
// Engine raw velocity is converted to world delta with 0.225, not 0.25.
constexpr float normalDx=1.29825044f, velocityScale=.225f;
struct Physics {float dx=normalDx, gravity=.216f*velocityScale, jump=11.180f*velocityScale, half=15.f, floor=90.f;float approachMargin=10.f, exitMargin=1.f, verticalMargin=2.f, supportOverlap=7.f;};
struct Path {std::vector<Body> states;std::vector<uint8_t> inputs;};
struct Forecast {uint64_t session=0;uint32_t anchor=0;bool partial=false;unsigned depth=0,checked=0;std::vector<Path> paths;};
inline float overlap(float x,float half,const Box& b){
    return std::max(0.f,std::min(x+half,b.r)-std::max(x-half,b.l));
}
inline bool step(const World& world, Physics ph, Body old, bool jump, Body& next){
    next=old;
    if(jump&&old.ground)next.vy=ph.jump;
    next.vy=std::max(-15.f*velocityScale,next.vy-ph.gravity);
    next.p.x+=ph.dx;next.p.y+=next.vy;next.ground=false;
    if(next.p.x+ph.half>=world.limit)return false;
    float floor=ph.floor;
    if(next.vy<=0){
        for(const auto& b:world.boxes){
            if(b.hazard||old.p.y-ph.half<b.t-.01f||next.p.y-ph.half>b.t)continue;
            float fall=old.p.y-next.p.y;
            float a=fall>0?std::clamp((old.p.y-ph.half-b.t)/fall,0.f,1.f):0.f;
            float x=old.p.x+(next.p.x-old.p.x)*a;
            // Require actual support, not a one-pixel grazing landing that the
            // real engine may reject. The solver must find an earlier landing.
            if(overlap(x,ph.half,b)>=ph.supportOverlap&&overlap(next.p.x,ph.half,b)>=ph.supportOverlap)
                floor=std::max(floor,b.t);
        }
        if(next.p.y-ph.half<=floor){next.p.y=floor+ph.half;next.vy=0;next.ground=true;}
    }
    for(const auto& b:world.boxes){
        const float left=b.l-(b.hazard?ph.approachMargin:0.f),right=b.r+(b.hazard?ph.exitMargin:0.f),top=b.t+(b.hazard?ph.verticalMargin:0.f);
        if(next.p.x+ph.half>left+.001f&&next.p.x-ph.half<right-.001f&&next.p.y+ph.half>b.b+.001f&&next.p.y-ph.half<top-.001f)return false;
    }
    return true;
}
// Clearance from real hazard rectangles, capped so distant objects do not dominate.
inline float clearance(const World& world,Physics ph,Body b){
    float best=32.f;
    for(const auto& o:world.boxes){
        if(!o.hazard||o.l>b.p.x+ph.half+32.f||o.r<b.p.x-ph.half-32.f)continue;
        float x=std::max({0.f,o.l-b.p.x-ph.half,b.p.x-ph.half-o.r});
        float y=std::max({0.f,o.b-b.p.y-ph.half,b.p.y-ph.half-o.t});
        best=std::min(best,std::max(x,y));
    }
    return best;
}
inline uint64_t key(Body b){
    auto y=static_cast<uint32_t>(std::lround(b.p.y*4.f));
    auto v=static_cast<uint32_t>(std::lround(b.vy*64.f));
    return (uint64_t(y)<<32)|(uint64_t(v&0x7fffffff)<<1)|uint64_t(b.ground);
}
inline Forecast solve(const World& world,Physics ph,Body start,uint64_t session,uint32_t tick,
    unsigned horizon=240,unsigned width=192,unsigned budgetMs=30,const std::atomic<uint64_t>* generation=nullptr,uint64_t expected=0){
    struct Node {Body body;unsigned parent,jumps;bool jump;float margin;};
    Forecast f;f.session=session;f.anchor=tick;f.partial=world.partial;
    horizon=std::clamp(horizon,1u,480u);width=std::clamp(width,1u,512u);
    std::vector<Node> arena;arena.reserve((horizon+1)*width);arena.push_back({start,0,0,false,32.f});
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
                if(step(world,ph,n.body,j!=0,b))candidates.push_back({b,id,n.jumps+j,j!=0,std::min(n.margin,clearance(world,ph,b))});
            }
        }
        if(candidates.empty())break;
        std::stable_sort(candidates.begin(),candidates.end(),[](const Node& a,const Node& b){if(a.jumps!=b.jumps)return a.jumps<b.jumps;return a.margin>b.margin;});
        std::unordered_set<uint64_t> seen;next.clear();
        for(const auto& n:candidates){
            if(!seen.insert(key(n.body)).second)continue;
            next.push_back(static_cast<unsigned>(arena.size()));arena.push_back(n);
            if(next.size()>=width)break;
        }
        current.swap(next);++f.depth;
    }
    for(unsigned i=0;i<current.size()&&f.paths.size()<16;i+=std::max(1u,static_cast<unsigned>(current.size()/16))){
        Path path;unsigned id=current[i];
        while(id){const auto& n=arena[id];path.states.push_back(n.body);path.inputs.push_back(n.jump);id=n.parent;}
        path.states.push_back(start);std::reverse(path.states.begin(),path.states.end());std::reverse(path.inputs.begin(),path.inputs.end());f.paths.push_back(std::move(path));
    }
    return f;
}
// A candidate is executable only at the actual observed tick and state.
enum class Action { Wait, Coast, Jump, Diverged };
inline Action path_action(const Forecast& f,const Path& p,uint64_t session,uint32_t tick,const Body& b){
    if(f.session!=session||tick<f.anchor)return Action::Wait;
    const size_t i=tick-f.anchor;
    if(i>=p.inputs.size()||i>=p.states.size())return Action::Wait;
    const auto& a=p.states[i];
    if(std::abs(a.p.x-b.p.x)>1.5f||std::abs(a.p.y-b.p.y)>2.f||std::abs(a.vy-b.vy)>.25f||a.ground!=b.ground)return Action::Diverged;
    if(p.inputs[i]&&!b.ground)return Action::Diverged;
    return p.inputs[i]?Action::Jump:Action::Coast;
}
inline Action action(const Forecast& f,uint64_t session,uint32_t tick,const Body& b){
    if(f.paths.empty())return Action::Wait;
    return path_action(f,f.paths.front(),session,tick,b);
}
// The displayed first candidate is not the only possible compatible route.
inline bool align_candidate(Forecast& f,uint64_t session,uint32_t tick,const Body& b,unsigned minimumRemaining=1){
    if(f.session!=session||tick<f.anchor||tick-f.anchor>=f.depth||f.depth-(tick-f.anchor)<minimumRemaining)return false;
    for(size_t i=0;i<f.paths.size();++i){
        auto a=path_action(f,f.paths[i],session,tick,b);
        if(a==Action::Coast||a==Action::Jump){
            if(i)std::swap(f.paths[0],f.paths[i]);
            return true;
        }
    }
    return false;
}
// Preserve an imminent committed jump across rolling re-plans. Otherwise a
// succession of equally valid forecasts can move the jump one tick later forever.
inline bool replace_plan(const Forecast& old,const Forecast& fresh,uint32_t tick,bool grounded){
    if(old.session!=fresh.session||old.paths.empty()||tick<old.anchor||tick>=old.anchor+old.depth)return true;
    if(fresh.paths.empty()||fresh.anchor+fresh.depth<=old.anchor+old.depth)return false;
    const auto& a=old.paths.front().inputs;const auto& b=fresh.paths.front().inputs;
    if(tick<fresh.anchor)return false;
    size_t i=tick-old.anchor,j=tick-fresh.anchor;
    if(i>=a.size()||j>=b.size())return false;
    if(!grounded)return false;
    for(size_t k=0;k<48&&i+k<a.size();++k){
        if(a[i+k]){
            // The imminent press must not move later, even if a new plan is longer.
            if(j+k>=b.size())return false;
            return std::find(b.begin()+j,b.begin()+j+k+1,uint8_t(1))!=b.begin()+j+k+1;
        }
    }
    return true;
}
inline bool compatible(const Body& a,const Body& b){
    return std::abs(a.p.x-b.p.x)<2.f&&std::abs(a.p.y-b.p.y)<2.f&&std::abs(a.vy-b.vy)<.2f&&a.ground==b.ground;
}
}
