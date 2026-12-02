import { useEffect, useRef } from 'react';

const VERT = 'attribute vec2 a;void main(){gl_Position=vec4(a,0.,1.);}';

/* A generated image of indigo light domes, cover-fit and quantised through a
   faded ordered Bayer 8x8 dither. The matrix crawls slowly and the image pans
   almost imperceptibly, so the halftone texture stays alive. Rendered at a third
   of the box for chunkier dither grain. */
const FRAG = `precision mediump float;
uniform vec2 uRes;uniform float uT;uniform sampler2D uTex;uniform vec2 uTexRes;
float hash(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float bayer2(vec2 a){a=floor(a);return fract(dot(a,vec2(.5,a.y*.75)));}
float bayer4(vec2 a){return bayer2(.5*a)*.25+bayer2(a);}
float bayer8(vec2 a){return bayer4(.5*a)*.25+bayer2(a);}
void main(){
 vec2 uv=gl_FragCoord.xy/uRes;
 float sa=uRes.x/uRes.y,rs=sa/(uTexRes.x/uTexRes.y);
 vec2 cv=uv-.5;
 cv+=vec2(sin(uT*.05),cos(uT*.04))*.015;
 if(rs>1.)cv.y/=rs;else cv.x*=rs;
 vec3 col=texture2D(uTex,cv+.5).rgb;
 float vig=smoothstep(1.35,.3,length((uv-.5)*vec2(uRes.x/uRes.y,1.)*1.1));
 col*=mix(.55,1.3,vig);
 col=pow(max(col,0.),vec3(1.0));
 float d=bayer8(gl_FragCoord.xy+floor(uT*1.5)*vec2(1.,3.));
 col=clamp(floor(col*6.+d)/6.,0.,1.);
 col*=.62;
 col+=(hash(gl_FragCoord.xy+uT)-.5)*.012;
 gl_FragColor=vec4(col,1.);}`;

/** Fills its parent with the dithered light-dome image. Stops off screen, draws
 * one still frame under reduced motion, and leaves the CSS ground showing when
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
    const uTex = ctx.getUniformLocation(prog, 'uTex');
    const uTexRes = ctx.getUniformLocation(prog, 'uTexRes');

    const tex = ctx.createTexture();
    ctx.bindTexture(ctx.TEXTURE_2D, tex);
    ctx.texImage2D(ctx.TEXTURE_2D, 0, ctx.RGB, 1, 1, 0, ctx.RGB, ctx.UNSIGNED_BYTE, new Uint8Array([4, 8, 20]));
    ctx.texParameteri(ctx.TEXTURE_2D, ctx.TEXTURE_WRAP_S, ctx.CLAMP_TO_EDGE);
    ctx.texParameteri(ctx.TEXTURE_2D, ctx.TEXTURE_WRAP_T, ctx.CLAMP_TO_EDGE);
    ctx.texParameteri(ctx.TEXTURE_2D, ctx.TEXTURE_MIN_FILTER, ctx.LINEAR);
    ctx.texParameteri(ctx.TEXTURE_2D, ctx.TEXTURE_MAG_FILTER, ctx.LINEAR);
    ctx.uniform1i(uTex, 0);
    ctx.uniform2f(uTexRes, 1, 1);
    let texW = 1;
    let texH = 1;
    const img = new Image();
    img.onload = () => {
      if (disposed) return;
      texW = img.naturalWidth;
      texH = img.naturalHeight;
      ctx.bindTexture(ctx.TEXTURE_2D, tex);
      ctx.pixelStorei(ctx.UNPACK_FLIP_Y_WEBGL, 1);
      ctx.texImage2D(ctx.TEXTURE_2D, 0, ctx.RGB, ctx.RGB, ctx.UNSIGNED_BYTE, img);
      draw();
      start();
    };
    img.src = `${import.meta.env.BASE_URL}hero-bg.jpg`;

    let disposed = false;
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
      if (disposed) return;
      resize();
      ctx.uniform2f(uRes, canvas.width, canvas.height);
      ctx.uniform2f(uTexRes, texW, texH);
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
      disposed = true;
      io.disconnect();
      ro.disconnect();
      document.removeEventListener('visibilitychange', start);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  return <canvas ref={ref} className="shader" aria-hidden="true" />;
}
