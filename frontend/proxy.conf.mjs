// Manda la API al backend, para que la página y la API parezcan el mismo origen.
export default {
  '/api': {
    target: 'http://127.0.0.1:8080',
    configure: (proxy) => {
      proxy.on('proxyRes', (proxyRes, _request, response) => {
        if (!proxyRes.headers['content-type']?.startsWith('text/event-stream')) return;
        // Sin esto, los avisos en directo no conectan hasta que llega el primer dato...
        setImmediate(() => response.flushHeaders());
        // ... ni se enteran de que el backend se ha apagado.
        proxyRes.once('close', () => response.end());
      });
    },
  },
};
