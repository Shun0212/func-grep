import { retry } from './retry';
const LIMIT = 3; // retry limit

describe('retry', () => {
  beforeEach(() => { reset(); });
  it('retries 3 times', async () => {
    await retry(fn, LIMIT);
    expect(fn).toHaveBeenCalledTimes(3);
  });
  describe('nested', () => {
    it('gives up', () => { retry(bad, 0); });
  });
});
