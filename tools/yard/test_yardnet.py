import sys
import tempfile
import unittest
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).parent))
import yardnet as net
from targets import A


class TestYardNet(unittest.TestCase):
    def test_absent_nir_and_missing_height_stay_exact_zero(self):
        c = 64
        raw = torch.zeros((c, c, 9), dtype=torch.uint8)
        raw[..., :3] = 120
        raw[..., 4] = 90
        raw[:32, :, 5] = 4
        values = torch.tensor([0, A["lawn"]], dtype=torch.int32)
        known = torch.ones(net.M)
        gen = torch.Generator().manual_seed(123)
        for _ in range(10):
            x, _, _, _ = net.augment_crop(raw, 0.0, values, known, gen, "cpu", blur_p=0.0)
            self.assertEqual(float(x[3].abs().max()), 0.0)
            self.assertEqual(float(x[5].abs().max()), 0.0)
            self.assertEqual(float(x[4][x[6] == 0].abs().max()), 0.0)

    def test_resume_matches_uninterrupted_steps(self):
        def run_steps(split_at=None):
            torch.manual_seed(7)
            gen = torch.Generator().manual_seed(7)
            m = net.UNet(pretrained=False, dec=(16, 16, 16, 16, 16), full=8)
            opt = net.make_optimizer(m, 1e-3, 0.25, 1e-2)
            sched = torch.optim.lr_scheduler.OneCycleLR(opt, [g["lr"] for g in opt.param_groups], total_steps=6, pct_start=0.2)
            ema = net.Ema(m)
            with tempfile.TemporaryDirectory() as td:
                ckpt = Path(td) / "last.pt"
                for step in range(1, 5):
                    x = torch.randint(0, 255, (2, net.IN, 64, 64), generator=gen).float()
                    t = torch.full((2, 64, 64), A["lawn"], dtype=torch.int32)
                    t[:, 10:30, 10:30] = A["house"]
                    mk = torch.zeros(2, net.M, 64, 64, dtype=torch.bool)
                    kn = torch.ones(2, net.M)
                    loss, _ = net.loss_fn(m(x), t, mk, kn)
                    opt.zero_grad(set_to_none=True)
                    loss.backward()
                    opt.step()
                    sched.step()
                    ema.step(m)
                    if split_at == step:
                        net.save_ckpt(ckpt, step, 0.5, m, ema, opt, sched, gen, step)
                        z = torch.load(ckpt, map_location="cpu", weights_only=False)
                        m = net.UNet(pretrained=False, dec=(16, 16, 16, 16, 16), full=8)
                        opt = net.make_optimizer(m, 1e-3, 0.25, 1e-2)
                        sched = torch.optim.lr_scheduler.OneCycleLR(opt, [g["lr"] for g in opt.param_groups], total_steps=6, pct_start=0.2)
                        ema = net.Ema(m)
                        for k, v in (("model", m), ("ema", ema.m), ("opt", opt), ("sched", sched)):
                            v.load_state_dict(z[k])
                        ema.n = int(z["step"])
                        torch.set_rng_state(z["torch_rng"])
                        gen.set_state(z["gen_rng"])
            return m.head.weight.detach().clone(), ema.m.head.weight.detach().clone()

        w1, e1 = run_steps(split_at=None)
        w2, e2 = run_steps(split_at=2)
        self.assertTrue(torch.allclose(w1, w2, atol=1e-6))
        self.assertTrue(torch.allclose(e1, e2, atol=1e-6))


if __name__ == "__main__":
    unittest.main()
