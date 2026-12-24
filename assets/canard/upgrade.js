/* Standard scheduling calls some system engines don't have yet. Pages that find
   them split long work up, so typing and scrolling stay smooth; pages that
   don't, block. Each is added only if the engine lacks it. */
(function () {
  'use strict';
  const define = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true });

  if (!('requestIdleCallback' in window)) {
    const waiting = new Map();
    let last = 0;
    define(window, 'requestIdleCallback', function requestIdleCallback(callback, options) {
      if (typeof callback !== 'function') throw new TypeError('requestIdleCallback needs a function');
      const id = ++last;
      const run = (didTimeout) => {
        const w = waiting.get(id);
        if (!w) return;
        cancelIdleCallback(id);
        const end = performance.now() + (didTimeout ? 0 : 12);
        callback({ didTimeout, timeRemaining: () => Math.max(0, end - performance.now()) });
      };
      const limit = options && options.timeout > 0 ? setTimeout(run, options.timeout, true) : 0;
      waiting.set(id, [setTimeout(run, 1, false), limit]);
      return id;
    });
    define(window, 'cancelIdleCallback', function cancelIdleCallback(id) {
      for (const t of waiting.get(id) || []) clearTimeout(t);
      waiting.delete(id);
    });
  }

  if (!('scheduler' in window)) {
    const ORDER = ['user-blocking', 'user-visible', 'background'];
    const queues = [[], [], []];
    const channel = new MessageChannel();
    let awake = false;
    const wake = () => {
      if (awake) return;
      awake = true;
      channel.port2.postMessage(0);
    };
    // One task a turn, most urgent first: input and drawing get in between.
    channel.port1.onmessage = () => {
      awake = false;
      const task = (queues.find((q) => q.length) || []).shift();
      if (queues.some((q) => q.length)) wake();
      if (task) task();
    };
    class Scheduler {
      postTask(callback, { signal, priority, delay = 0 } = {}) {
        if (priority !== undefined && !ORDER.includes(priority)) return Promise.reject(new TypeError(`${priority} isn't a task priority`));
        return new Promise((resolve, reject) => {
          const stop = () => { over = true; reject(signal.reason); };
          let over = false;
          if (signal?.aborted) return stop();
          signal?.addEventListener('abort', stop, { once: true });
          const queue = queues[ORDER.indexOf(priority || signal?.priority || 'user-visible')] || queues[1];
          const add = () => {
            queue.push(() => {
              signal?.removeEventListener('abort', stop);
              if (over) return;
              try { resolve(callback()); } catch (e) { reject(e); }
            });
            wake();
          };
          if (delay > 0) setTimeout(add, delay); else add();
        });
      }
      // Work already begun goes ahead of work not yet started.
      yield() {
        return new Promise((resolve) => { queues[0].unshift(resolve); wake(); });
      }
    }
    define(window, 'Scheduler', Scheduler);
    define(window, 'scheduler', new Scheduler());
  }
})();
