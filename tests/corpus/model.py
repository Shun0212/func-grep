import retry_lib
from x import retry as r

RETRIES = {
    "retry": 3,
}


class Model(Base):  # retry-aware
    #: number of retries
    retries = 3

    # helper below
    def retry(self):
        pass

    if RETRY_ENABLED:
        retry_mode = "fast"
