# SDK scene entry points

[start.rv](start.rv) calls the host module. [host.rv](host.rv) adapts scene exit values, while [entry.rv](entry.rv) calls the private scene entry point. The example builder uses this split to leave scene-local tests and helpers in their own scope.

[Back to scripts](../README.md)
