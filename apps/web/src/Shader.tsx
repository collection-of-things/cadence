import { useEffect, useRef } from 'react';

const VERT = 'attribute vec2 a;void main(){gl_Position=vec4(a,0.,1.);}';

/* A dark scene lit by clean warm domes — saturated amber and gold light with
   deep black falloff, never mixed into mud — quantised through an ordered
   Bayer dither. The domes drift through the fixed dither matrix, so the
   halftone shimmers as the light moves. Rendered at half resolution. */
const FRAG = `precision mediump float;
uniform vec2 uRes;uniform float uT;
float hash(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float noise(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);
 return mix(mix(hash(i),hash(i+vec2(1.,0.)),f.x),mix(hash(i+vec2(0.,1.)),hash(i+vec2(1.,1.)),f.x),f.y);}
float fbm(vec2 p){float v=0.,a=.5;for(int i=0;i<4;i++){v+=a*noise(p);p=p*2.03+11.7;a*=.5;}return v;}
float bayer2(vec2 a){a=floor(a);return fract(dot(a,vec2(.5,a.y*.75)));}
float bayer4(vec2 a){return bayer2(.5*a)*.25+bayer2(a);}
float bayer8(vec2 a){return bayer4(.5*a)*.25+bayer2(a);}
void main(){
 vec2 uv=gl_FragCoord.xy/uRes;
 vec2 p=(uv-.5)*vec2(uRes.x/uRes.y,1.)*1.1;
 vec2 warp=vec2(fbm(p*1.1+uT*.045),fbm(p*1.1-uT*.036+9.2))-.5;
 vec2 q=p+warp*.9;
 vec2 m0=vec2(sin(uT*.093),cos(uT*.071+1.3))*vec2(.55,.22)+vec2(-.3,-.34)+warp*.3;
 vec2 m1=vec2(sin(uT*.067+2.4),cos(uT*.088+4.1))*vec2(.5,.2)+vec2(.38,-.18)-warp*.25;
 vec2 m2=vec2(sin(uT*.119+4.3),cos(uT*.097+2.6))*vec2(.45,.2)+vec2(.02,-.48)+warp*.4;
 float w0=exp(-2.9*dot(q-m0,q-m0));
 float w1=exp(-4.2*dot(q-m1,q-m1));
 float w2=exp(-7.0*dot(q-m2,q-m2));
 float wash=exp(-1.1*dot(q,q));
 vec3 col=vec3(.018,.010,.008);
 col+=vec3(.55,.10,.04)*wash*.12;
 col+=vec3(.95,.36,.08)*w0*1.7;
 col+=vec3(1.,.62,.22)*w1*1.35;
 col+=vec3(1.,.86,.58)*w2*1.5;
 float folds=fbm(vec2(q.x*1.5+q.y*.6,q.y*3.)-uT*.028);
 col*=.68+.55*folds;
 float vig=smoothstep(1.35,.3,length((uv-.5)*vec2(uRes.x/uRes.y,1.)*1.1));
 col*=mix(.15,1.,vig);
 col=col/(1.+col*.3);
 col=pow(max(col,0.),vec3(1.35));
 col*=mix(.28,1.,smoothstep(1.,.3,uv.y));
 float d=bayer8(gl_FragCoord.xy+floor(uT*1.5)*vec2(1.,3.));
 col=floor(col*8.+d)/8.;
 col+=(hash(gl_FragCoord.xy+uT)-.5)*.012;
 gl_FragColor=vec4(col,1.);}`;

/** Fills its parent with a slow warm colour field. Stops off screen, draws one
 * still frame under reduced motion, and leaves the CSS ground showing when
 * WebGL is refused. */
export function Shader() {
  const ref = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    let gl: WebGLRenderingContext | null = null;
    try {
      gl = canvas.getContext('webgl', { alpha: false, depth: false, stencil: false, antialias: false, powerPreference: 'low-power' });
    } catch {
      gl = null;
    }
    if (!gl) return;
    const ctx = gl;
    const compile = (type: number, src: string) => {
      const s = ctx.createShader(type)!;
      ctx.shaderSource(s, src);
      ctx.compileShader(s);
      return s;
    };
    const prog = ctx.createProgram()!;
    ctx.attachShader(prog, compile(ctx.VERTEX_SHADER, VERT));
    ctx.attachShader(prog, compile(ctx.FRAGMENT_SHADER, FRAG));
    ctx.linkProgram(prog);
    if (!ctx.getProgramParameter(prog, ctx.LINK_STATUS)) return;
    ctx.useProgram(prog);
    ctx.bindBuffer(ctx.ARRAY_BUFFER, ctx.createBuffer());
    ctx.bufferData(ctx.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), ctx.STATIC_DRAW);
    const loc = ctx.getAttribLocation(prog, 'a');
    ctx.enableVertexAttribArray(loc);
    ctx.vertexAttribPointer(loc, 2, ctx.FLOAT, false, 0, 0);
    const uRes = ctx.getUniformLocation(prog, 'uRes');
    const uT = ctx.getUniformLocation(prog, 'uT');

    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    let visible = true;
    let frame = 0;
    let last = 0;
    let t = 40;

    const resize = () => {
      const w = Math.max(2, Math.round(canvas.clientWidth / 2));
      const h = Math.max(2, Math.round(canvas.clientHeight / 2));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
        ctx.viewport(0, 0, w, h);
      }
    };
    const draw = () => {
      resize();
      ctx.uniform2f(uRes, canvas.width, canvas.height);
      ctx.uniform1f(uT, t);
      ctx.drawArrays(ctx.TRIANGLES, 0, 3);
      canvas.dataset.live = '';
    };
    const tick = (now: number) => {
      frame = 0;
      if (now - last >= 33) {
        t += Math.min(0.1, (now - (last || now)) / 1000) * 1.6;
        last = now;
        draw();
      }
      if (visible && !still && !document.hidden) frame = requestAnimationFrame(tick);
    };
    const start = () => {
      if (!frame && visible && !still && !document.hidden) {
        last = 0;
        frame = requestAnimationFrame(tick);
      }
    };

    draw();
    start();
    const io = new IntersectionObserver(([e]) => {
      visible = e?.isIntersecting ?? true;
      start();
    });
    io.observe(canvas);
    const ro = new ResizeObserver(draw);
    ro.observe(canvas);
    document.addEventListener('visibilitychange', start);
    return () => {
      io.disconnect();
      ro.disconnect();
      document.removeEventListener('visibilitychange', start);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  return <canvas ref={ref} className="shader" aria-hidden="true" />;
}
