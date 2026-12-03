// Isolate server.js's actual Socket.IO handlers from Next and persistent stores.
// The HTTP page handler is incidental to this test and always responds 404.
const next = require.resolve('next');
require.cache[next] = {
  id: next, filename: next, loaded: true, exports: () => ({
    prepare: () => Promise.resolve(),
    getRequestHandler: () => (_req, res) => { res.writeHead(404); res.end(); },
  }),
};
const http = require('node:http');
const listen = http.Server.prototype.listen;
http.Server.prototype.listen = function(port, callback) {
  return listen.call(this, port, '127.0.0.1', callback);
};
