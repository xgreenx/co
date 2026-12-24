// Whether the browser draws with a graphics chip.

/** @import { WebGLRenderer } from 'three' */

/** Without one a picture may hold only what a processor draws in time. @param {WebGLRenderer} renderer */
export function chipless(renderer) {
  const gl = renderer.getContext()
  const told = gl.getExtension('WEBGL_debug_renderer_info')
  return !!told && /swiftshader|llvmpipe|software|basic render/i.test(gl.getParameter(told.UNMASKED_RENDERER_WEBGL))
}
