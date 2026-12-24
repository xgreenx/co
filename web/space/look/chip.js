// Whether the browser draws with a graphics chip, and when that has done its work.

/** @import { WebGLRenderer } from 'three' */

/** Without one a picture may hold only what a processor draws in time. @param {WebGLRenderer} renderer */
export function chipless(renderer) {
  const gl = renderer.getContext()
  const told = gl.getExtension('WEBGL_debug_renderer_info')
  return !!told && /swiftshader|llvmpipe|software|basic render/i.test(gl.getParameter(told.UNMASKED_RENDERER_WEBGL))
}

/**
 * Once all that was drawn so far is done. What is painted once waits for this between two pieces: the browser takes
 * them at once and hands them on, and the page stands still while the chip works them off in one go.
 * @param {WebGLRenderer} renderer @returns {Promise<void>}
 */
export function rested(renderer) {
  const gl = /** @type {WebGL2RenderingContext} */ (renderer.getContext())
  const mark = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0)
  gl.flush()
  return new Promise((done) => {
    const look = () => {
      // The browser tells of it by no event.
      if (mark && gl.clientWaitSync(mark, 0, 0) === gl.TIMEOUT_EXPIRED) return void setTimeout(look)
      gl.deleteSync(mark)
      done()
    }
    setTimeout(look)
  })
}
