@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var back: texture_2d<f32>;
@group(0) @binding(2) var output: texture_storage_2d<rgba8unorm,write>;
@group(0) @binding(3) var<storage,read> p: array<f32>;
@group(0) @binding(4) var coverage: texture_2d<f32>;
const z=vec3f(0.);
const one=vec3f(1.);
fn straight(c:vec4f)->vec3f {return c.rgb/max(c.a,0.000001);}
fn lum(c:vec3f)->f32{return dot(c,vec3f(.3,.59,.11));}
fn low(c:vec3f)->f32{return min(c.r,min(c.g,c.b));}
fn high(c:vec3f)->f32{return max(c.r,max(c.g,c.b));}
fn sat(c:vec3f)->f32{return high(c)-low(c);}
fn setSat(c:vec3f,s:f32)->vec3f{return (c-low(c))*s/max(sat(c),.000001);}
fn setLum(c:vec3f,l:f32)->vec3f{
    var v=c+(l-lum(c));
    let a=low(v); let b=high(v);
    if a<0.{v=l+(v-l)*l/max(l-a,.000001);}
    if b>1.{v=l+(v-l)*(1.-l)/max(b-l,.000001);}
    return v;
}
fn hard(b:vec3f,s:vec3f)->vec3f{return select(2.*s*b,one-2.*(one-b)*(one-s),s>vec3f(.5));}
fn blend(b:vec3f,s:vec3f,m:i32)->vec3f{
    switch m {
        case 1:{return min(one,b+s);}
        case 2:{return b*s;}
        case 3:{return b+s-b*s;}
        case 4:{return hard(s,b);}
        case 5:{return min(b,s);}
        case 6:{return max(b,s);}
        case 7:{return min(one,b/max(one-s,vec3f(.000001)));}
        case 8:{return one-min(one,(one-b)/max(s,vec3f(.000001)));}
        case 9:{return hard(b,s);}
        case 10:{
            let d=select(((16.*b-12.)*b+4.)*b,sqrt(b),b>vec3f(.25));
            return select(b-(one-2.*s)*b*(one-b),b+(2.*s-one)*(d-b),s>vec3f(.5));
        }
        case 11:{return abs(b-s);}
        case 12:{return b+s-2.*b*s;}
        case 13:{return setLum(setSat(s,sat(b)),lum(b));}
        case 14:{return setLum(setSat(b,sat(s)),lum(b));}
        case 15:{return setLum(s,lum(b));}
        case 16:{return setLum(b,lum(s));}
        default:{return s;}
    }
}
fn at(x:vec2i)->vec4f{
    if any(x<vec2i(0)) || any(x>=vec2i(textureDimensions(src))){return vec4f(0.);}
    return textureLoad(src,x,0);
}
fn sampleAt(x:vec2f)->vec4f{
    let i=vec2i(floor(x));let f=fract(x);
    return mix(mix(at(i),at(i+vec2i(1,0)),f.x),mix(at(i+vec2i(0,1)),at(i+vec2i(1,1)),f.x),f.y);
}
fn lut(x:vec3u,n:u32)->vec3f{
    let j=8u+3u*(x.x+n*(x.y+n*x.z));return vec3f(p[j],p[j+1u],p[j+2u]);
}
// Reproduce each rgba8unorm store/load between consecutive operations.
fn rgba8(c:vec4f)->vec4f{
    return floor(vec4f(clamp(c.rgb,z,vec3f(c.a)),c.a)*255.+.5)*(1./255.);
}
fn solidTexel(c:vec4f,i:vec2i,dims:vec2i)->vec4f{
    return select(c,vec4f(0.),any(i<vec2i(0)) || any(i>=dims));
}
fn solids(x:vec2i)->vec4f{
    var dst=at(x);
    let dims=vec2i(textureDimensions(src));
    for(var k=0u;k<u32(p[1]);k++){
        let j=2u+k*12u;
        let pos=vec2f(x)+.5-vec2f(p[j+5],p[j+6]);
        let uv=vec2f(dot(pos,vec2f(p[j+1],p[j+3])),dot(pos,vec2f(p[j+2],p[j+4])));
        let q=uv+vec2f(dims)*.5-.5;
        let i=vec2i(floor(q));
        if any(i < vec2i(-1)) || any(i>=dims) {continue;}
        var c=rgba8(vec4f(p[j+8],p[j+9],p[j+10],1.)*p[j+11]);
        if any(i<vec2i(0)) || any(i+1>=dims) {
            let f=fract(q);
            c=mix(mix(solidTexel(c,i,dims),solidTexel(c,i+vec2i(1,0),dims),f.x),
                  mix(solidTexel(c,i+vec2i(0,1),dims),solidTexel(c,i+vec2i(1,1),dims),f.x),f.y);
        }
        let s=rgba8(c*p[j+7]);
        dst=rgba8(s+dst*(1.-s.a));
    }
    return dst;
}
// Preserve both RGBA8 round trips (paint, then transformed layer) and
// bilinear sampling without materializing a full ellipse texture.
fn ellipse(i:vec2i,dims:vec2i)->vec4f{
    if any(i<vec2i(0)) || any(i>=dims){return vec4f(0.);}
    let halfSize=vec2f(p[8],p[9]);
    let pos=vec2f(i)+.5-vec2f(dims)*.5;
    let d=(length(pos/halfSize)-1.)*min(halfSize.x,halfSize.y);
    let fill=rgba8(vec4f(p[11],p[12],p[13],1.)*(p[14]*clamp(.5-d,0.,1.)));
    if p[10]<=0. {return fill;}
    let a=p[18]*clamp(.5+p[10]*.5-abs(d),0.,1.);
    return rgba8(fill*(1.-a)+vec4f(p[15],p[16],p[17],1.)*a);
}
fn sampleEllipse(q:vec2f)->vec4f{
    let dims=vec2i(textureDimensions(src));
    let i=vec2i(floor(q));let f=fract(q);
    let a=ellipse(i,dims);
    if all(f==vec2f(0.)){return a;}
    return mix(mix(a,ellipse(i+vec2i(1,0),dims),f.x),
               mix(ellipse(i+vec2i(0,1),dims),ellipse(i+vec2i(1,1),dims),f.x),f.y);
}
fn run(x:vec2i)->vec4f{
    let op=i32(p[0]);let xy=vec2f(x);
    if op==31{return solids(x);}
    if op==18{return vec4f(p[1],p[2],p[3],1.)*p[4];}
    if op==19 || op==32 || op==33{
        let pos=xy+.5-vec2f(p[5],p[6]);
        let uv=vec2f(dot(pos,vec2f(p[1],p[3])),dot(pos,vec2f(p[2],p[4])));
        let q=uv+vec2f(textureDimensions(src))*.5-.5;
        if op==19{return sampleAt(q)*p[7];}
        var layer:vec4f;
        if op==32 {layer=sampleEllipse(q);} else {layer=sampleAt(q);}
        let fg=rgba8(layer*p[7]);
        return fg+textureLoad(back,x,0)*(1.-fg.a);
    }
    if op==24 {
        // Pixel-center UV * map size, with exact integer rounding at texel edges.
        let dims=textureDimensions(back);
        let pos=(2u*vec2u(x)+1u)*dims/(2u*textureDimensions(src));
        let b=textureLoad(back,min(pos,dims-1u),0);
        if b.a==0. {return at(x);}
        return sampleAt(xy+(straight(b).rg-.5)*b.a*vec2f(p[1],p[2]));
    }
    let s=at(x);let b=textureLoad(back,x,0);
    if op==0{return s+b*(1.-s.a);}
    if op==17{return b*s.a;}
    if op<17{return vec4f(s.rgb*(1.-b.a)+b.rgb*(1.-s.a)+s.a*b.a*blend(straight(b),straight(s),op),s.a+b.a*(1.-s.a));}
    if op==20{
        var sum=vec4f(0.);var total=0.;
        for(var i=-i32(p[1]);i<=i32(p[1]);i++){
            let q=sampleAt(xy+vec2f(p[2],p[3])*f32(i));
            let w=exp(-f32(i*i)*p[4]);
            let a=w*select(0.,1.,lum(straight(q))>=p[5]);
            sum+=q*a;total+=w;
        }
        return sum/total;
    }
    if op==21{return b+clamp(s*p[1],vec4f(0.),vec4f(1.))*(1.-b.a)+vec4f(s.rgb*p[1]*b.a,0.);}
    let c=straight(s);
    if op==22{
        let ix=vec3u(round(c*255.));
        return vec4f(p[1u+ix.r],p[257u+ix.g],p[513u+ix.b],1.)*s.a;
    }
    if op==23{
        let n=u32(p[1]);
        let u=clamp((c-vec3f(p[2],p[3],p[4]))/vec3f(p[5],p[6],p[7]),z,one)*(p[1]-1.);
        let base=min(vec3u(u),vec3u(n-2u));let f=u-vec3f(base);
        var result=z;
        for(var i=0u;i<8u;i++){
            let d=vec3u(i&1u,(i>>1u)&1u,i>>2u);
            let w=select(one-f,f,d==vec3u(1u));
            result+=lut(base+d,n)*w.x*w.y*w.z;
        }
        return vec4f(result,1.)*s.a;
    }
    if op==25{return s*smoothstep(p[4],p[4]+p[5],distance(c,vec3f(p[1],p[2],p[3])));}
    if op==30{
        var opacity=p[1];
        if p[2]!=0. {opacity*=textureLoad(coverage,x,0).a;}
        return mix(b,s,opacity);
    }
    let mask=select(b.a,dot(b.rgb,vec3f(.2126,.7152,.0722)),op>=28);
    return s*select(mask,1.-mask,op==27||op==29);
}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u){
    if any(id.xy>=textureDimensions(output)){return;}
    let c=run(vec2i(id.xy));
    textureStore(output,vec2i(id.xy),floor(vec4f(clamp(c.rgb,z,vec3f(c.a)),c.a)*255.+.5)/255.);
}
