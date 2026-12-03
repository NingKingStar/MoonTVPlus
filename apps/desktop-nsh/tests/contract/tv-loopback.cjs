// server.js's plain listen(port) defaults to all network interfaces. Constrain
// the disposable fixture before loading it, including its HTTP and socket hub.
const net = require('node:net');
const fetch = globalThis.fetch;
globalThis.fetch = function(input, init) {
  const url = new URL(typeof input === 'string' || input instanceof URL ? input : input.url);
  if (!['127.0.0.1','localhost','[::1]'].includes(url.hostname)) {
    return Promise.resolve(new Response('{}',{status:503,statusText:'External provider disabled in isolated UI test'}));
  }
  return fetch(input,init);
};
const listen = net.Server.prototype.listen;
net.Server.prototype.listen = function (...args) {
  if (typeof args[0] === 'number' && typeof args[1] !== 'string') {
    args.splice(1, 0, '127.0.0.1');
  }
  return listen.apply(this, args);
};
