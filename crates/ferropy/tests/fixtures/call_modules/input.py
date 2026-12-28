import handlers
from handlers import handler

numbers = [1, 2, 3]
named = {"x": 1, "y": 2}

print(handlers.handler(1))
print(handlers.handler(*[1]))
print(handlers.handler(*numbers))
print(handlers.handler(k=4, n=2))
print(handlers.handler(1, **named))
print(handlers.handler(*numbers, z=1, **named))
print(handlers.holder.inner(*numbers, k2=2))
print(handlers.handlers[1](*numbers, **named))
print(handlers.Handler(5)(*numbers, **named))
print(handler(*numbers, **named))
print(handlers.handler(handlers.replace()))
print(handlers.handler(*numbers))
print(handler(*numbers))
