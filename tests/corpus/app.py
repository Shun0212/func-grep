import os

@decorator
def load_config(path):
    with open(path) as f:
        return parse(f.read())

def save_config(path, data):
    def encode():
        return dump(data)
    with open(path, "w") as f:
        f.write(encode())

class Cache:
    def get(self, key):
        if self.expired(key):  # キャッシュ切れ
            return None
        return self.store[key]

    def expired(self, key):
        return False
