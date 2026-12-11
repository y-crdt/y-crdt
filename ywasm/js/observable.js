/**
 * Event emitter compatible with lib0 `ObservableV2`.
 */
export class Observable {
  constructor () {
    /**
     * @type {Map<string, Set<Function>>}
     */
    this._observers = new Map()
  }

  /**
   * @template {Function} F
   * @param {string} name
   * @param {F} f
   * @return {F}
   */
  on (name, f) {
    let observers = this._observers.get(name)
    if (observers === undefined) {
      observers = new Set()
      this._observers.set(name, observers)
    }
    observers.add(f)
    return f
  }

  /**
   * @param {string} name
   * @param {Function} f
   */
  once (name, f) {
    /**
     * @param {...any} args
     */
    const _f = (...args) => {
      this.off(name, _f)
      f(...args)
    }
    this.on(name, _f)
  }

  /**
   * @param {string} name
   * @param {Function} f
   */
  off (name, f) {
    const observers = this._observers.get(name)
    if (observers !== undefined) {
      observers.delete(f)
      if (observers.size === 0) {
        this._observers.delete(name)
      }
    }
  }

  /**
   * Calls listeners of `name` with `args`. Listeners added meanwhile are not called.
   *
   * @param {string} name
   * @param {Array<any>} args
   */
  emit (name, args) {
    return Array.from(this._observers.get(name) ?? []).forEach(f => f(...args))
  }

  destroy () {
    this._observers = new Map()
  }
}
