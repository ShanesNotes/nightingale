use gp_driver::{
    CoreChoice, MemoryCap, MemoryLaw, Options, Outcome, ParticleState, RateMlp, Reaction, RunSpec,
    SidecarError, Stamp, StepperError, StoichSystem, SupportBounds, TeachError, Teacher,
    particle_state_bits_equal, slice_benchmark_fixture,
};
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gp19").join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn completed_dir(outcome: Outcome) -> PathBuf {
    match outcome {
        Outcome::Complete(path) | Outcome::AlreadyPresent(path) => path,
        other => panic!("expected completed outcome, got {other:?}"),
    }
}

#[test]
fn checkpoint_sidecar_paired_branches_match_fresh_runs_byte_for_byte_and_l1_refuses_tamper() {
    let dir = scratch("sidecar_parity");
    let bundle_dir = dir.join("bundle");
    let fresh_out = dir.join("fresh");
    let branch_out = dir.join("branched");
    let core = CoreChoice::NgSolver {
        cap_ms: NonZeroU32::new(10).expect("nonzero"),
    };
    let options = Options {
        cap: MemoryCap::gb(8),
        source_commit: "c".repeat(40),
    };
    let prefix_spec = RunSpec::parse(
        "gp-run 1\ncore ng-solver cap-ms 10\nend-ms 3500\nevent at-ms 1000 trunk 0 legs horizontal\nvariant none\n",
    )
    .expect("prefix spec");
    let control_spec = prefix_spec.clone();
    let challenge_spec = RunSpec::parse(
        "gp-run 1\ncore ng-solver cap-ms 10\nend-ms 3500\nevent at-ms 1000 trunk 0 legs horizontal\nevent at-ms 2000 trunk 1000 legs standing\nvariant none\n",
    )
    .expect("challenge spec");

    let producer = Teacher::new(&core).expect("producer teacher");
    producer
        .save_checkpoint(
            &prefix_spec,
            Stamp::after_anchor_ms(1500).expect("stamp"),
            &options,
            &bundle_dir,
        )
        .expect("checkpoint bundle");

    let fresh_ctrl = completed_dir(
        producer
            .run(&control_spec, &options, &fresh_out)
            .expect("fresh control"),
    );
    let fresh_chal = completed_dir(
        producer
            .run(&challenge_spec, &options, &fresh_out)
            .expect("fresh challenge"),
    );

    // Separate Teacher simulates cross-process branch with empty in-memory identity cache.
    let resumer = Teacher::new(&core).expect("resumer teacher");
    let branch_ctrl = completed_dir(
        resumer
            .resume_branch(&bundle_dir, &control_spec, &options, &branch_out)
            .expect("branch control"),
    );
    let branch_chal = completed_dir(
        resumer
            .resume_branch(&bundle_dir, &challenge_spec, &options, &branch_out)
            .expect("branch challenge"),
    );

    for (fresh, branched, label) in [
        (&fresh_ctrl, &branch_ctrl, "control"),
        (&fresh_chal, &branch_chal, "challenge"),
    ] {
        for file in [
            "edges.npy",
            "beats.npy",
            "steps.npy",
            "samples.npy",
            "applied.npy",
            "lens.npy",
        ] {
            let a = fs::read(fresh.join(file)).expect("fresh table");
            let b = fs::read(branched.join(file)).expect("branched table");
            assert_eq!(a, b, "{label}: {file} must match byte-for-byte");
        }
        let sum_a = fs::read_to_string(fresh.join("summary.txt")).expect("fresh summary");
        let sum_b = fs::read_to_string(branched.join("summary.txt")).expect("branch summary");
        for key in [
            "last_seal",
            "end_revision",
            "end_time_ns",
            "end_state",
            "end_continuation",
            "end_segment",
            "end_modes",
            "end_streams",
            "end_applied",
            "end_waiting",
            "end_ledger",
        ] {
            let va = gp_driver::summary_value(&sum_a, key).expect(key);
            let vb = gp_driver::summary_value(&sum_b, key).expect(key);
            assert_eq!(va, vb, "{label}: summary {key}");
        }
    }

    // L1: host must refuse any checkpoint whose SHA-256 disagrees with recorded sidecar before Session::resume.
    let tampered_bundle = dir.join("tampered-bundle");
    copy_dir(&bundle_dir, &tampered_bundle);
    let ckpt_path = tampered_bundle.join("checkpoint.bin");
    let mut bytes = fs::read(&ckpt_path).expect("ckpt");
    if let Some(last) = bytes.last_mut() {
        *last ^= 0x01;
    }
    fs::write(&ckpt_path, bytes).expect("write tampered");
    let err = resumer
        .resume_branch(
            &tampered_bundle,
            &control_spec,
            &options,
            &dir.join("tampered-out"),
        )
        .expect_err("L1 must refuse tampered checkpoint before Session::resume");
    assert!(matches!(
        err,
        TeachError::Sidecar(SidecarError::CheckpointDigestMismatch)
    ));

    // L1: bundle.txt manifest tampering and prefix table tampering must also be refused before resume.
    let bad_manifest = dir.join("bad-manifest");
    copy_dir(&bundle_dir, &bad_manifest);
    let mut btxt = fs::read_to_string(bad_manifest.join("bundle.txt")).expect("bundle.txt");
    btxt = btxt.replace("capture_version 2", "capture_version 99");
    fs::write(bad_manifest.join("bundle.txt"), btxt).expect("write bad manifest");
    assert!(matches!(
        resumer.resume_branch(
            &bad_manifest,
            &control_spec,
            &options,
            &dir.join("out-bad-manifest")
        ),
        Err(TeachError::Sidecar(SidecarError::ManifestMismatch))
    ));

    let bad_prefix = dir.join("bad-prefix");
    copy_dir(&bundle_dir, &bad_prefix);
    let mut steps = fs::read(bad_prefix.join("steps.npy")).expect("steps.npy");
    if let Some(last) = steps.last_mut() {
        *last ^= 0x01;
    }
    fs::write(bad_prefix.join("steps.npy"), steps).expect("write bad steps");
    assert!(matches!(
        resumer.resume_branch(&bad_prefix, &control_spec, &options, &dir.join("out-bad-prefix")),
        Err(TeachError::Sidecar(SidecarError::PrefixTableDigestMismatch))
    ));

    // L1: tampered catalogue.txt in bundle must also be refused before copying.
    let bad_cat = dir.join("bad-catalogue");
    copy_dir(&bundle_dir, &bad_cat);
    let cat_text = fs::read_to_string(bad_cat.join("catalogue.txt")).expect("catalogue.txt");
    let mut lines: Vec<&str> = cat_text.lines().collect();
    let first_row = lines
        .iter()
        .position(|line| line.starts_with("row "))
        .expect("row 0");
    let second_row = lines
        .iter()
        .enumerate()
        .skip(first_row + 1)
        .find_map(|(idx, line)| line.starts_with("row ").then_some(idx))
        .expect("row 1");
    lines.swap(first_row, second_row);
    fs::write(bad_cat.join("catalogue.txt"), lines.join("\n") + "\n").expect("write swapped catalogue");
    assert!(matches!(
        resumer.resume_branch(&bad_cat, &control_spec, &options, &dir.join("out-bad-cat")),
        Err(TeachError::Sidecar(SidecarError::PrefixTableDigestMismatch))
    ));

    let wrong_commit = Options {
        cap: MemoryCap::gb(8),
        source_commit: "d".repeat(40),
    };
    assert!(matches!(
        resumer.resume_branch(
            &bundle_dir,
            &control_spec,
            &wrong_commit,
            &dir.join("out-wrong-commit")
        ),
        Err(TeachError::Sidecar(SidecarError::SourceCommitMismatch))
    ));

    // Check enqueued suffix arrival provenance in challenge summary and overshoot checkpoint at spec.end().
    let chal_sum = fs::read_to_string(branch_chal.join("summary.txt")).expect("chal summary");
    assert_ne!(
        gp_driver::summary_value(&chal_sum, "enqueued").expect("enqueued"),
        "none",
        "suffix branch event must record enqueue revision"
    );
    let end_bundle = dir.join("end-bundle");
    producer
        .save_checkpoint(
            &prefix_spec,
            Stamp::after_anchor_ms(3500).expect("stamp"),
            &options,
            &end_bundle,
        )
        .expect("overshoot checkpoint at spec.end()");
    let end_branch = completed_dir(
        resumer
            .resume_branch(&end_bundle, &control_spec, &options, &dir.join("end-out"))
            .expect("resume from overshoot checkpoint"),
    );
    assert_eq!(
        fs::read(fresh_ctrl.join("steps.npy")).expect("fresh steps"),
        fs::read(end_branch.join("steps.npy")).expect("end branch steps"),
    );
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("mkdir");
    for entry in fs::read_dir(src).expect("read_dir") {
        let entry = entry.expect("entry");
        let dest = dst.join(entry.file_name());
        fs::copy(entry.path(), dest).expect("copy");
    }
}

#[test]
fn stoich_rk4_batch_1_matches_batch_64_bit_for_bit_and_conserves_ledger() {
    for (dt_ms, steps) in [(100u64, 3_000u64), (10u64, 30_000u64)] {
        let (system, mut batch, traits, drive) = slice_benchmark_fixture(64, dt_ms);
        let until_ns = steps * dt_ms * 1_000_000;
        let initial = batch.clone();
        let ratio = system
            .rollout_batch(&mut batch, &traits, &drive, until_ns)
            .expect("batch rollout");
        assert!(
            ratio <= 1.0,
            "dt_ms={dt_ms} ledger ratio {ratio} must stay within 64*eps*scale"
        );

        for i in 0..64usize {
            let mut solo = initial[i].clone();
            system
                .advance_particle(i, &mut solo, &traits[i], &drive, until_ns)
                .expect("solo rollout");
            assert!(
                particle_state_bits_equal(&solo, &batch[i]),
                "dt_ms={dt_ms} particle {i} differed between batch=1 and batch=64"
            );
        }
    }
}

#[test]
fn stoich_rk4_achieves_fourth_order_convergence_on_smooth_rates() {
    let make_sys = |dt_ns: u64| StoichSystem {
        n_pools: 2,
        n_memories: 1,
        n_traits: 1,
        n_drives: 1,
        dt_ns,
        max_halvings: 0,
        reactions: vec![
            Reaction {
                stoich: vec![(0, -1), (1, 1)],
                donor_km: vec![(0, 10.0)],
                base_rate: 0.4,
                w_pool: vec![(0, 0.01)],
                w_mem: vec![(0, 0.2)],
                w_trait: vec![(0, 0.1)],
                w_drive: vec![(0, 0.0)],
                bias: 0.3,
                mlp: Some(RateMlp {
                    input_dim: 5,
                    w1: vec![vec![0.01, -0.005, 0.1, 0.05, 0.0]; 4],
                    b1: vec![0.1, -0.1, 0.05, 0.0],
                    w2: vec![0.2, -0.15, 0.1, 0.05],
                    b2: 0.5,
                }),
            },
            Reaction {
                stoich: vec![(1, -1), (0, 1)],
                donor_km: vec![(1, 10.0)],
                base_rate: 0.25,
                w_pool: vec![(1, 0.005)],
                w_mem: vec![(0, -0.1)],
                w_trait: vec![(0, 0.05)],
                w_drive: vec![(0, 0.1)],
                bias: 0.2,
                mlp: None,
            },
        ],
        memory_laws: vec![MemoryLaw {
            target: 0,
            decay: 0.1,
            bias: 0.2,
            w_pool: vec![(0, 0.002)],
            w_mem: vec![],
            w_trait: vec![(0, 0.1)],
            w_drive: vec![(0, 0.1)],
        }],
        support: None,
    };
    let run_with_dt = |dt_ns: u64| -> f64 {
        let sys = make_sys(dt_ns);
        let mut st = ParticleState::new(vec![100.0, 50.0], vec![0.3], 2);
        sys.advance_particle(0, &mut st, &[1.0], &[0.5], 4_000_000_000)
            .expect("smooth rollout");
        st.z[0]
    };
    let ref_z = run_with_dt(12_500_000);
    let err_h = (run_with_dt(200_000_000) - ref_z).abs();
    let err_h2 = (run_with_dt(100_000_000) - ref_z).abs();
    let err_h4 = (run_with_dt(50_000_000) - ref_z).abs();
    let threshold = 8.0 * 2.0_f64.sqrt();
    let ratio1 = err_h / err_h2;
    let ratio2 = err_h2 / err_h4;
    assert!(
        ratio1 >= threshold && ratio2 >= threshold,
        "expected RK4 halving ratio >= {threshold:.3} (order >= 3.5), got {ratio1:.3}, {ratio2:.3}"
    );
}

#[test]
fn stoich_rk4_step_halving_recovers_near_zero_and_refuses_without_clamping() {
    let sys_ok = StoichSystem {
        n_pools: 2,
        n_memories: 0,
        n_traits: 0,
        n_drives: 0,
        dt_ns: 200_000_000,
        max_halvings: 8,
        reactions: vec![Reaction {
            stoich: vec![(0, -1), (1, 1)],
            donor_km: vec![(0, 0.1)],
            base_rate: 12.0,
            w_pool: vec![],
            w_mem: vec![],
            w_trait: vec![],
            w_drive: vec![],
            bias: 2.0,
            mlp: None,
        }],
        memory_laws: vec![],
        support: None,
    };
    let mut state = ParticleState::new(vec![1.0, 10.0], vec![], 1);
    sys_ok
        .advance_particle(0, &mut state, &[], &[], 200_000_000)
        .expect("step halving prevents negative pool");
    assert!(state.halvings > 0, "expected adaptive step halving");
    assert!(state.z[0] >= 0.0);

    let mut sys_no_halve = sys_ok.clone();
    sys_no_halve.max_halvings = 0;
    let mut stuck = ParticleState::new(vec![1.0, 10.0], vec![], 1);
    let err = sys_no_halve
        .advance_particle(0, &mut stuck, &[], &[], 200_000_000)
        .expect_err("L11 must fail instead of clamping negative state");
    assert!(matches!(
        err,
        StepperError::NegativePool {
            particle: 0,
            pool: 0,
            ..
        }
    ));

    // Atomic rollback: if a second half-step fails after the first half succeeds, state stays untouched.
    let mut sys_one_halve = StoichSystem {
        n_pools: 2,
        n_memories: 0,
        n_traits: 0,
        n_drives: 0,
        dt_ns: 200_000_000,
        max_halvings: 1,
        reactions: vec![Reaction {
            stoich: vec![(0, -1), (1, 1)],
            donor_km: vec![(0, 0.1)],
            base_rate: 3.0,
            w_pool: vec![],
            w_mem: vec![],
            w_trait: vec![],
            w_drive: vec![],
            bias: 2.0,
            mlp: None,
        }],
        memory_laws: vec![],
        support: None,
    };
    let initial_half = ParticleState::new(vec![1.0, 10.0], vec![], 1);
    let mut atomic_state = initial_half.clone();
    let half_err = sys_one_halve
        .advance_particle(0, &mut atomic_state, &[], &[], 200_000_000)
        .expect_err("second half-step must fail cleanly");
    assert!(matches!(half_err, StepperError::NegativePool { pool: 0, .. }));
    assert!(particle_state_bits_equal(&atomic_state, &initial_half));

    // Batch check reports the actual failed particle index.
    sys_one_halve.reactions[0].base_rate = 0.01;
    let p0 = ParticleState::new(vec![5.0, 10.0], vec![], 1);
    let p1 = ParticleState::new(vec![-0.25, 10.0], vec![], 1);
    let idx_err = sys_one_halve
        .rollout_batch(&mut [p0, p1], &[vec![], vec![]], &[], 200_000_000)
        .expect_err("negative initial pool on particle 1");
    assert!(matches!(
        idx_err,
        StepperError::NegativePool {
            particle: 1,
            pool: 0,
            ..
        }
    ));
}

#[test]
fn stoich_rk4_arbitrary_chunking_and_support_bounds_preserve_exact_state_bits() {
    let (mut sys_tight, mut batch_tight, traits, drive) = slice_benchmark_fixture(1, 100);
    let mut sys_loose = sys_tight.clone();
    sys_tight.support = Some(SupportBounds {
        min_z: vec![130.0; 16],
        max_z: vec![200.0; 16],
    });
    sys_loose.support = Some(SupportBounds {
        min_z: vec![0.0; 16],
        max_z: vec![10_000.0; 16],
    });
    let mut state_tight = batch_tight.remove(0);
    let mut state_chunked = state_tight.clone();
    let mut state_loose = state_tight.clone();

    sys_tight
        .advance_particle(0, &mut state_tight, &traits[0], &drive, 10_000_000_000)
        .expect("tight");
    sys_loose
        .advance_particle(0, &mut state_loose, &traits[0], &drive, 10_000_000_000)
        .expect("loose");

    // Chunk at irregular mid-step timestamps (L5): must not clip or alter final state.
    let mut t = 137_000_000u64;
    while t < 10_000_000_000 {
        sys_tight
            .advance_particle(0, &mut state_chunked, &traits[0], &drive, t)
            .expect("chunk");
        t += 137_000_000;
    }
    sys_tight
        .advance_particle(0, &mut state_chunked, &traits[0], &drive, 10_000_000_000)
        .expect("final chunk");

    assert!(particle_state_bits_equal(&state_tight, &state_chunked));
    assert!(state_tight.excursions > 0 && state_loose.excursions == 0);
    assert_eq!(state_tight.z.len(), state_loose.z.len());
    for (a, b) in state_tight.z.iter().zip(&state_loose.z) {
        assert_eq!(
            a.to_bits(),
            b.to_bits(),
            "support cutoff must never perturb state"
        );
    }
}
