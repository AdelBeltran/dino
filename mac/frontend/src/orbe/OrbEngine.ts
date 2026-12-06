import * as THREE from "three";
import { EffectComposer } from "three/examples/jsm/postprocessing/EffectComposer.js";
import { RenderPass } from "three/examples/jsm/postprocessing/RenderPass.js";
import { UnrealBloomPass } from "three/examples/jsm/postprocessing/UnrealBloomPass.js";
import { OutputPass } from "three/examples/jsm/postprocessing/OutputPass.js";

export type OrbState = "idle" | "listening" | "talking" | "thinking" | "working";

type Look = {
  deep: string;
  milk: string;
  rimTop: string;
  rimBottom: string;
  tint: string;
  glow: string;
  glowPower: number;
  swirl: number;
  wobble: number;
  ringSpeed: number;
  arcs: number;
  drift: number;
};

const LOOKS: Record<OrbState, Look> = {
  idle: {
    deep: "#0a2228",
    milk: "#8cc4ca",
    rimTop: "#c8f6ff",
    rimBottom: "#ff8a2a",
    tint: "#5cb6c2",
    glow: "#2a8f9c",
    glowPower: 0.22,
    swirl: 0.25,
    wobble: 0.012,
    ringSpeed: 0.08,
    arcs: 0.18,
    drift: 0.6,
  },
  listening: {
    deep: "#062a33",
    milk: "#62c4d2",
    rimTop: "#c8f6ff",
    rimBottom: "#ff9a3c",
    tint: "#3fb6c8",
    glow: "#4fd8ff",
    glowPower: 0.08,
    swirl: 0.45,
    wobble: 0.02,
    ringSpeed: 0.22,
    arcs: 0.4,
    drift: 1,
  },
  talking: {
    deep: "#2a1206",
    milk: "#f2b27a",
    rimTop: "#ffe2b8",
    rimBottom: "#ff6a12",
    tint: "#ff9a4a",
    glow: "#ff7a1a",
    glowPower: 0.08,
    swirl: 0.5,
    wobble: 0.02,
    ringSpeed: 0.3,
    arcs: 0.4,
    drift: 1.2,
  },
  thinking: {
    deep: "#10242a",
    milk: "#7f9ba1",
    rimTop: "#d6eef2",
    rimBottom: "#ffb15a",
    tint: "#6f9299",
    glow: "#6f9aa3",
    glowPower: 0.1,
    swirl: 1.1,
    wobble: 0.016,
    ringSpeed: 0.12,
    arcs: 0.28,
    drift: 0.5,
  },
  working: {
    deep: "#08303a",
    milk: "#7fd0d8",
    rimTop: "#7fe9ff",
    rimBottom: "#ffa040",
    tint: "#3fc6d6",
    glow: "#1fb0c4",
    glowPower: 0.1,
    swirl: 0.8,
    wobble: 0.03,
    ringSpeed: 2.2,
    arcs: 0.85,
    drift: 3,
  },
};

const NOISE = /* glsl */ `
vec3 mod289(vec3 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec4 mod289(vec4 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec4 permute(vec4 x) { return mod289(((x * 34.0) + 1.0) * x); }
vec4 taylorInvSqrt(vec4 r) { return 1.79284291400159 - 0.85373472095314 * r; }
float snoise(vec3 v) {
  const vec2 C = vec2(1.0 / 6.0, 1.0 / 3.0);
  const vec4 D = vec4(0.0, 0.5, 1.0, 2.0);
  vec3 i = floor(v + dot(v, C.yyy));
  vec3 x0 = v - i + dot(i, C.xxx);
  vec3 g = step(x0.yzx, x0.xyz);
  vec3 l = 1.0 - g;
  vec3 i1 = min(g.xyz, l.zxy);
  vec3 i2 = max(g.xyz, l.zxy);
  vec3 x1 = x0 - i1 + C.xxx;
  vec3 x2 = x0 - i2 + C.yyy;
  vec3 x3 = x0 - D.yyy;
  i = mod289(i);
  vec4 p = permute(permute(permute(
    i.z + vec4(0.0, i1.z, i2.z, 1.0))
    + i.y + vec4(0.0, i1.y, i2.y, 1.0))
    + i.x + vec4(0.0, i1.x, i2.x, 1.0));
  float n_ = 0.142857142857;
  vec3 ns = n_ * D.wyz - D.xzx;
  vec4 j = p - 49.0 * floor(p * ns.z * ns.z);
  vec4 x_ = floor(j * ns.z);
  vec4 y_ = floor(j - 7.0 * x_);
  vec4 x = x_ * ns.x + ns.yyyy;
  vec4 y = y_ * ns.x + ns.yyyy;
  vec4 h = 1.0 - abs(x) - abs(y);
  vec4 b0 = vec4(x.xy, y.xy);
  vec4 b1 = vec4(x.zw, y.zw);
  vec4 s0 = floor(b0) * 2.0 + 1.0;
  vec4 s1 = floor(b1) * 2.0 + 1.0;
  vec4 sh = -step(h, vec4(0.0));
  vec4 a0 = b0.xzyw + s0.xzyw * sh.xxyy;
  vec4 a1 = b1.xzyw + s1.xzyw * sh.zzww;
  vec3 p0 = vec3(a0.xy, h.x);
  vec3 p1 = vec3(a0.zw, h.y);
  vec3 p2 = vec3(a1.xy, h.z);
  vec3 p3 = vec3(a1.zw, h.w);
  vec4 norm = taylorInvSqrt(vec4(dot(p0, p0), dot(p1, p1), dot(p2, p2), dot(p3, p3)));
  p0 *= norm.x; p1 *= norm.y; p2 *= norm.z; p3 *= norm.w;
  vec4 m = max(0.6 - vec4(dot(x0, x0), dot(x1, x1), dot(x2, x2), dot(x3, x3)), 0.0);
  m = m * m;
  return 42.0 * dot(m * m, vec4(dot(p0, x0), dot(p1, x1), dot(p2, x2), dot(p3, x3)));
}
float fbm(vec3 p) {
  float sum = 0.0;
  float amp = 0.5;
  for (int i = 0; i < 4; i++) {
    sum += amp * snoise(p);
    p *= 2.02;
    amp *= 0.5;
  }
  return sum;
}
`;

const SURFACE_VERTEX = /* glsl */ `
uniform float uTime;
uniform float uLevel;
uniform float uWobble;
varying vec3 vNormalW;
varying vec3 vViewDir;
varying vec3 vObj;
${NOISE}
void main() {
  vec3 pos = position;
  float bump = snoise(normal * 1.5 + vec3(uTime * 0.6));
  pos += normal * bump * (uWobble + uLevel * 0.08);
  vObj = normalize(position);
  vec4 world = modelMatrix * vec4(pos, 1.0);
  vNormalW = normalize(mat3(modelMatrix) * normal);
  vViewDir = cameraPosition - world.xyz;
  gl_Position = projectionMatrix * viewMatrix * world;
}
`;

const CORE_FRAGMENT = /* glsl */ `
uniform float uTime;
uniform float uLevel;
uniform float uSwirl;
uniform vec3 uDeep;
uniform vec3 uMilk;
uniform vec3 uRimTop;
uniform vec3 uRimBottom;
varying vec3 vNormalW;
varying vec3 vViewDir;
varying vec3 vObj;
${NOISE}
void main() {
  vec3 n = normalize(vNormalW);
  vec3 v = normalize(vViewDir);
  float fres = pow(1.0 - max(dot(n, v), 0.0), 2.2);
  float t = uTime * uSwirl;
  vec3 p = vObj * 1.7;
  vec3 q = vec3(
    fbm(p + vec3(0.0, t * 0.35, 0.0)),
    fbm(p + vec3(5.2, 1.3, -t * 0.3)),
    fbm(p + vec3(-t * 0.25, 2.8, 1.1))
  );
  float f = fbm(p + 1.8 * q);
  vec3 base = mix(uDeep, uMilk, smoothstep(-0.35, 0.65, f));
  base += uMilk * 0.3 * smoothstep(0.45, 0.95, f);
  float vertical = vObj.y * 0.5 + 0.5;
  vec3 rim = mix(uRimBottom, uRimTop, smoothstep(0.25, 0.8, vertical));
  vec3 color = base * (0.32 + 0.4 * (1.0 - fres));
  color += rim * fres * (0.85 + uLevel * 0.35);
  color += uMilk * 0.04 * (1.0 - fres) * (1.0 + uLevel * 0.5);
  gl_FragColor = vec4(color, 1.0);
}
`;

const COMET_VERTEX = /* glsl */ `
uniform float uFlip;
uniform float uRadius;
uniform float uCap;
varying vec2 vUv;
void main() {
  vUv = uv;
  float along = mix(uv.x, 1.0 - uv.x, uFlip);
  float bulb = 1.0 + smoothstep(1.0 - uCap * 6.0, 1.0 - uCap, along) * 0.35;
  float cap = clamp((along - (1.0 - uCap)) / uCap, 0.0, 1.0);
  float width = pow(along, 1.1) * bulb * sqrt(1.0 - cap * cap);
  vec3 center = vec3(normalize(position.xy) * uRadius, 0.0);
  vec3 shaped = center + (position - center) * max(width, 0.04);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(shaped, 1.0);
}
`;

const COMET_FRAGMENT = /* glsl */ `
uniform float uAlpha;
uniform float uFlip;
uniform vec3 uColor;
varying vec2 vUv;
void main() {
  float along = mix(vUv.x, 1.0 - vUv.x, uFlip);
  float fade = smoothstep(0.0, 0.3, along);
  float tail = pow(along, 1.6) * fade;
  float head = smoothstep(0.86, 0.99, along);
  float edge = 1.0 - abs(cos(vUv.y * 6.2831853));
  float power = min((fade * 0.3 + tail * 1.1 + head * 2.6) * uAlpha, 1.0 + head * 0.9);
  gl_FragColor = vec4(uColor * power * (0.6 + edge * 0.4), 1.0);
}
`;

function glowTexture() {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 128;
  const ctx = canvas.getContext("2d")!;
  const gradient = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
  gradient.addColorStop(0, "rgba(255,255,255,1)");
  gradient.addColorStop(0.35, "rgba(255,255,255,0.35)");
  gradient.addColorStop(1, "rgba(255,255,255,0)");
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, 128, 128);
  return new THREE.CanvasTexture(canvas);
}

export class OrbEngine {
  private renderer: THREE.WebGLRenderer;
  private composer: EffectComposer;
  private bloom: UnrealBloomPass;
  private camera: THREE.PerspectiveCamera;
  private rig = new THREE.Group();
  private orbit = new THREE.Group();
  private coreMesh: THREE.Mesh;
  private coreUniforms: Record<string, THREE.IUniform>;
  private glow: THREE.Sprite;
  private comets: { spinner: THREE.Group; uniforms: Record<string, THREE.IUniform>; speed: number }[] = [];
  private clock = new THREE.Clock();
  private frame = 0;
  private observer: ResizeObserver;
  private state: OrbState = "idle";
  private target = 0;
  private level = 0;
  private kick = 0;
  private glowScale = 4;
  private bloomBase = 0.75;
  private pointer = new THREE.Vector2();
  private live = {
    deep: new THREE.Color(),
    milk: new THREE.Color(),
    rimTop: new THREE.Color(),
    rimBottom: new THREE.Color(),
    tint: new THREE.Color(),
    glow: new THREE.Color(),
    glowPower: 0,
    swirl: 0,
    wobble: 0,
    ringSpeed: 0,
    arcs: 0,
    drift: 0,
  };

  constructor(private host: HTMLElement, options: { compact?: boolean; core?: boolean } = {}) {
    const compact = Boolean(options.compact);
    const core = Boolean(options.core);
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, premultipliedAlpha: false });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setClearColor(0x000000, 0);
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 0.9;
    host.appendChild(this.renderer.domElement);
    const fade = "radial-gradient(circle closest-side at 50% 50%, #000 82%, transparent 100%)";
    Object.assign(this.renderer.domElement.style, { display: "block", maskImage: fade, webkitMaskImage: fade });

    const scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(compact ? 32 : 35, 1, 0.1, 50);
    this.camera.position.set(0, 0, core ? 4.05 : compact ? 6.8 : 7.6);
    this.glowScale = core ? 2.5 : 4;
    scene.add(this.rig);

    const look = LOOKS.idle;
    this.live.deep.set(look.deep);
    this.live.milk.set(look.milk);
    this.live.rimTop.set(look.rimTop);
    this.live.rimBottom.set(look.rimBottom);
    this.live.tint.set(look.tint);
    this.live.glow.set(look.glow);
    Object.assign(this.live, {
      glowPower: look.glowPower,
      swirl: look.swirl,
      wobble: look.wobble,
      ringSpeed: look.ringSpeed,
      arcs: look.arcs,
      drift: look.drift,
    });

    this.glow = new THREE.Sprite(
      new THREE.SpriteMaterial({
        map: glowTexture(),
        color: this.live.glow,
        transparent: true,
        blending: THREE.AdditiveBlending,
        depthWrite: false,
        opacity: look.glowPower,
      }),
    );
    this.glow.scale.setScalar(this.glowScale);
    this.glow.position.z = -1.5;
    this.rig.add(this.glow);

    this.coreUniforms = {
      uTime: { value: 0 },
      uLevel: { value: 0 },
      uWobble: { value: look.wobble },
      uSwirl: { value: look.swirl },
      uDeep: { value: this.live.deep },
      uMilk: { value: this.live.milk },
      uRimTop: { value: this.live.rimTop },
      uRimBottom: { value: this.live.rimBottom },
    };
    this.coreMesh = new THREE.Mesh(
      new THREE.IcosahedronGeometry(0.82, compact ? 24 : 64),
      new THREE.ShaderMaterial({
        uniforms: this.coreUniforms,
        vertexShader: SURFACE_VERTEX,
        fragmentShader: CORE_FRAGMENT,
      }),
    );
    this.rig.add(this.coreMesh);

    const additive = { transparent: true, blending: THREE.AdditiveBlending, depthWrite: false, side: THREE.DoubleSide };

    if (!core) [
      { radius: 1.12, tiltX: 1.15, tiltY: 0.35, speed: 1.0 },
      { radius: 1.27, tiltX: -0.95, tiltY: -0.55, speed: -0.75 },
      { radius: 1.42, tiltX: 0.25, tiltY: 1.25, speed: 0.55 },
      { radius: 1.19, tiltX: -0.4, tiltY: 0.95, speed: -0.9 },
      { radius: 1.35, tiltX: 1.6, tiltY: -1.05, speed: 0.65 },
    ].forEach((orbit) => {
      const arc = Math.PI * 0.55;
      const tube = compact ? 0.05 : 0.026;
      const uniforms = {
        uAlpha: { value: 0.6 },
        uFlip: { value: orbit.speed < 0 ? 1 : 0 },
        uRadius: { value: orbit.radius },
        uCap: { value: (tube * 1.35) / (arc * orbit.radius) },
        uColor: { value: new THREE.Color("#ff7414") },
      };
      const comet = new THREE.Mesh(
        new THREE.TorusGeometry(orbit.radius, tube, 16, 480, arc),
        new THREE.ShaderMaterial({ uniforms, vertexShader: COMET_VERTEX, fragmentShader: COMET_FRAGMENT, ...additive }),
      );
      const pivot = new THREE.Group();
      pivot.rotation.set(orbit.tiltX, orbit.tiltY, 0);
      const spinner = new THREE.Group();
      spinner.add(comet);
      pivot.add(spinner);
      this.orbit.add(pivot);
      this.comets.push({ spinner, uniforms, speed: orbit.speed });
    });
    if (!core) this.rig.add(this.orbit);

    this.composer = new EffectComposer(this.renderer);
    this.composer.addPass(new RenderPass(scene, this.camera));
    this.bloomBase = compact ? 0.4 : 0.42;
    this.bloom = new UnrealBloomPass(new THREE.Vector2(256, 256), this.bloomBase, 0.5, 0.28);
    this.composer.addPass(this.bloom);
    this.composer.addPass(new OutputPass());

    this.observer = new ResizeObserver(() => this.resize());
    this.observer.observe(host);
    this.resize();
    window.addEventListener("pointermove", this.onPointer);
    this.frame = requestAnimationFrame(this.tick);
  }

  setState(state: OrbState) {
    if (state === "listening" && this.state !== "listening" && this.state !== "talking") this.kick = 1;
    this.state = state;
  }

  setLevel(value: number) {
    this.target = Math.max(0, Math.min(1, value));
  }

  boost(amount = 1) {
    this.kick = Math.max(this.kick, Math.min(1, amount));
  }

  dispose() {
    cancelAnimationFrame(this.frame);
    this.observer.disconnect();
    window.removeEventListener("pointermove", this.onPointer);
    this.composer.dispose();
    this.renderer.dispose();
    this.renderer.forceContextLoss();
    this.renderer.domElement.remove();
  }

  private onPointer = (event: PointerEvent) => {
    this.pointer.set((event.clientX / window.innerWidth) * 2 - 1, (event.clientY / window.innerHeight) * 2 - 1);
  };

  private resize() {
    const width = Math.max(1, this.host.clientWidth);
    const height = Math.max(1, this.host.clientHeight);
    this.renderer.setSize(width, height, false);
    this.renderer.domElement.style.width = `${width}px`;
    this.renderer.domElement.style.height = `${height}px`;
    this.composer.setSize(width, height);
    this.bloom.setSize(width, height);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
  }

  private tick = () => {
    this.frame = requestAnimationFrame(this.tick);
    const dt = Math.min(this.clock.getDelta(), 0.05);
    const time = this.clock.elapsedTime;
    const look = LOOKS[this.state];
    const ease = 1 - Math.exp(-dt * 3.5);
    const live = this.live;

    live.deep.lerp(new THREE.Color(look.deep), ease);
    live.milk.lerp(new THREE.Color(look.milk), ease);
    live.rimTop.lerp(new THREE.Color(look.rimTop), ease);
    live.rimBottom.lerp(new THREE.Color(look.rimBottom), ease);
    live.tint.lerp(new THREE.Color(look.tint), ease);
    live.glow.lerp(new THREE.Color(look.glow), ease);
    for (const key of ["glowPower", "swirl", "wobble", "ringSpeed", "arcs", "drift"] as const) {
      live[key] += (LOOKS.idle[key] - live[key]) * ease;
    }

    const rise = this.target > this.level ? 0.45 : 0.08;
    this.level += (this.target - this.level) * rise;
    const voiced = this.state === "listening" || this.state === "talking";
    const heard = voiced ? Math.min(0.6, this.level * 1.2) : 0;
    const speech =
      this.state === "talking" && this.level < 0.04
        ? Math.max(0, Math.sin(time * 9.1) * Math.sin(time * 3.7 + 1)) * 0.5
        : 0;
    const beat = this.state === "thinking" ? 1.4 : this.state === "working" ? 0.9 : 0;
    const listen = this.state === "listening" && this.level < 0.04
      ? (Math.sin(time * 2.6) * 0.5 + 0.5) * 0.32
      : 0;
    const rhythm = Math.max(listen, beat ? Math.exp(-((time % beat) / beat) * 4) * 0.5 : 0);
    this.kick = Math.max(0, this.kick - dt * 0.9);
    const voice = Math.min(0.6, Math.max(heard, speech, rhythm, this.kick * 0.6));
    const breath = Math.sin(time * 1.4) * 0.5 + 0.5;

    this.coreUniforms.uTime.value = time;
    this.coreUniforms.uLevel.value = voice;
    this.coreUniforms.uWobble.value = live.wobble;
    this.coreUniforms.uSwirl.value = live.swirl;

    this.coreMesh.scale.setScalar(1 + voice * 0.14 + breath * 0.015);
    this.coreMesh.rotation.y += dt * 0.15;

    const glowMaterial = this.glow.material as THREE.SpriteMaterial;
    glowMaterial.color.copy(live.glow);
    const calling = this.state === "listening" || this.state === "talking";
    glowMaterial.opacity = calling ? 0 : live.glowPower * (0.85 + breath * 0.15);
    this.glow.scale.setScalar(this.glowScale);
    this.bloom.strength = this.bloomBase;

    if (this.comets.length) {
      this.orbit.rotation.x = Math.sin(time * 0.3) * 0.1;
      this.orbit.rotation.y = Math.cos(time * 0.23) * 0.15;
      this.comets.forEach((comet) => {
        comet.spinner.rotation.z += dt * comet.speed * (0.7 + live.ringSpeed * 1.4 + voice * 1.5);
        comet.uniforms.uAlpha.value = 0.35 + live.arcs * 0.55 + voice * 0.25;      });
    }

    this.rig.rotation.y += (this.pointer.x * 0.22 - this.rig.rotation.y) * ease;
    this.rig.rotation.x += (this.pointer.y * 0.16 - this.rig.rotation.x) * ease;

    this.composer.render();
  };
}
