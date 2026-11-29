import { useEffect, useRef } from 'react';

const VERT = 'attribute vec2 a;void main(){gl_Position=vec4(a,0.,1.);}';

/* The same kind of field the app paints behind Now Playing: four soft colour
   blobs drifting over a domain-warped noise field. All low frequency, so it
   is drawn at a third of the box and upscaled. */
const FRAG = `precision mediump float;
uniform vec2 uRes;uniform float uT;
float hash(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float noise(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);
 return mix(mix(hash(i),hash(i+vec2(1.,0.)),f.x),mix(hash(i+vec2(0.,1.)),hash(i+vec2(1.,1.)),f.x),f.y);}
float fbm(vec2 p){float v=0.,a=.5;for(int i=0;i<4;i++){v+=a*noise(p);p=p*2.03+11.7;a*=.5;}return v;}
void main(){
 vec2 uv=gl_FragCoord.xy/uRes;
 vec2 p=(uv-.5)*vec2(uRes.x/uRes.y,1.)*1.1;
 vec2 warp=vec2(fbm(p*1.2+uT*.05),fbm(p*1.2-uT*.04+9.2))-.5;
 vec2 q=p+warp*1.1;
 vec3 c0=vec3(.96,.54,.36);
 vec3 c1=vec3(.80,.20,.14);
 vec3 c2=vec3(1.,.78,.56);
 vec3 c3=vec3(.42,.10,.12);
 vec2 m0=vec2(sin(uT*.093),cos(uT*.071+1.3))*vec2(.7,.3)+vec2(-.35,-.3)+warp*.35;
 vec2 m1=vec2(sin(uT*.067+2.4),cos(uT*.088+4.1))*vec2(.6,.3)+vec2(.45,-.25)-warp*.3;
 vec2 m2=vec2(sin(uT*.119+4.3),cos(uT*.097+2.6))*vec2(.5,.25)+vec2(0.,-.5)+warp*.5;
 vec2 m3=vec2(sin(uT*.052+5.6),cos(uT*.061+.7))*vec2(.7,.3)+vec2(.1,.35);
 float w0=exp(-2.6*dot(q-m0,q-m0));
 float w1=exp(-2.2*dot(q-m1,q-m1));
 float w2=exp(-5.5*dot(q-m2,q-m2))*.55;
 float w3=exp(-1.8*dot(q-m3,q-m3))*.9;
 vec3 col=vec3(.10,.045,.04);
 col+=c0*w0*.62+c1*w1*.7+c2*w2+c3*w3;
 float folds=fbm(vec2(q.x*1.6+q.y*.6,q.y*3.2)-uT*.03);
 col*=.78+.42*folds;
 col*=mix(.62,1.,smoothstep(1.,.25,uv.y));
 col+=(hash(gl_FragCoord.xy+uT)-.5)*.018;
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
      const w = Math.max(2, Math.round(canvas.clientWidth / 3));
      const h = Math.max(2, Math.round(canvas.clientHeight / 3));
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
