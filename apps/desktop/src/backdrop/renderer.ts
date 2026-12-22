// Draws the shader in shader.ts on a canvas. Setup never blocks the window:
// the program links in the background where the driver can, and `ready`
// resolves false when WebGL 2 is missing or the program does not link.

import { FRAGMENT_SHADER, RAMP_STOPS, VERTEX_SHADER } from "./shader.ts";

export interface Frame {
  center: [number, number];
  radius: number;
  time: number;
  tilt: [number, number];
  from: number;
  to: number;
  mix: number;
  gap: number;
  light: number;
  strength: number;
}

export interface Renderer {
  ready: Promise<boolean>;
  draw(frame: Frame): void;
  dispose(): void;
}

const LINK_POLL_MS = 30;

export function createRenderer(canvas: HTMLCanvasElement, ramp: Float32Array): Renderer | null {
  if (ramp.length !== RAMP_STOPS * 3) throw new Error(`the metal ramp needs ${RAMP_STOPS} colours`);
  const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false, powerPreference: "low-power" });
  if (gl === null) return null;

  const program = gl.createProgram();
  for (const [type, source] of [
    [gl.VERTEX_SHADER, VERTEX_SHADER],
    [gl.FRAGMENT_SHADER, FRAGMENT_SHADER],
  ] as const) {
    const shader = gl.createShader(type);
    if (shader === null) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  gl.linkProgram(program);

  const parallel = gl.getExtension("KHR_parallel_shader_compile");
  const uniforms = new Map<string, WebGLUniformLocation | null>();
  const at = (name: string) => uniforms.get(name) ?? null;
  let disposed = false;

  const linked = async (): Promise<boolean> => {
    while (parallel && !disposed && !gl.isContextLost() && !gl.getProgramParameter(program, parallel.COMPLETION_STATUS_KHR)) {
      await new Promise((resolve) => setTimeout(resolve, LINK_POLL_MS));
    }
    if (disposed || gl.isContextLost() || !gl.getProgramParameter(program, gl.LINK_STATUS)) return false;
    // biome-ignore lint/correctness/useHookAtTopLevel: WebGL's useProgram is not a React hook.
    gl.useProgram(program);
    for (const name of ["center", "radius", "time", "tilt", "from", "to", "mix", "gap", "light", "strength", "ramp"]) {
      uniforms.set(name, gl.getUniformLocation(program, `u_${name}`));
    }
    gl.uniform3fv(at("ramp"), ramp);
    return true;
  };

  return {
    ready: linked(),
    draw(frame) {
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(at("center"), ...frame.center);
      gl.uniform1f(at("radius"), frame.radius);
      gl.uniform1f(at("time"), frame.time);
      gl.uniform2f(at("tilt"), ...frame.tilt);
      gl.uniform1i(at("from"), frame.from);
      gl.uniform1i(at("to"), frame.to);
      gl.uniform1f(at("mix"), frame.mix);
      gl.uniform1f(at("gap"), frame.gap);
      gl.uniform1f(at("light"), frame.light);
      gl.uniform1f(at("strength"), frame.strength);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose() {
      disposed = true;
      gl.deleteProgram(program);
    },
  };
}
