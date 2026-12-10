//! 사전등록 draft 0.3 파이프라인의 정답 있는 통합 시험(작은 격자, 빠른 실행).
//!
//! 전체 튜닝(172 설정)은 릴리스 빌드에서 수십 초가 걸리므로 여기서는 하지 않는다. 대신:
//! - 30 일 시계열은 §3 에 따라 NOT EVALUABLE 이어야 한다(튜닝 전에 끝난다).
//! - 64 일, 독립 잡음(표준편차 1 dB) 격자에 B0-static 하나를 넣어 채점 전체를 돌린다. 주입 전력이 클수록
//!   재현율이 커야 하고, 깨끗한 실행의 실현 오경보율은 α 를 넘지 않아야 한다.

use wavemanta_core::delta::gate::baselines::{Method, Scale};
use wavemanta_core::delta::gate::grid::Grid;
use wavemanta_core::delta::gate::protocol::{
    self, ALPHA, DELTA_MIN, EVAL_SEEDS, GateOptions, SNR_BASE_DB,
};
use wavemanta_core::delta::gate::window;
use wavemanta_core::delta::rng::Rng;
use wavemanta_core::delta::series::{MS_PER_DAY, PsdSeries};

/// 2026-01-05 00:00 UTC (월요일, 현지 시간 UTC).
const BASE_MS: i64 = 1_767_571_200_000;

/// 15 분 간격, 빈 64 개(n_f = 2, J = 32), 잡음 N(0, 1) dB.
fn noisy_series(days: usize, seed: u64) -> PsdSeries {
    let per_day = 96usize;
    let n_bins = 64usize;
    let step = MS_PER_DAY / per_day as i64;
    let n_rows = days * per_day;
    let mut rng = Rng::new(seed);
    let db: Vec<f32> = (0..n_rows * n_bins).map(|_| rng.normal() as f32).collect();
    PsdSeries {
        n_bins,
        freq_start_hz: 2.4e9,
        freq_step_hz: 1e6,
        tz_offset_minutes: 0,
        quantity: None,
        // 합성 시험 입력임을 표시한다(한 번에 실행은 합성 입력에만 허용된다).
        source: serde_json::json!({"generator": "wavemanta delta-synth (test fixture)"}),
        timestamps_ms: (0..n_rows as i64).map(|r| BASE_MS + r * step).collect(),
        db,
    }
}

/// `noisy_series` 의 평가 구간(격자 날 36..64)을 NaN 으로 가린 복사본. 튜닝 단계가 보는 입력이다.
fn masked_eval(s: &PsdSeries, first_eval_day: usize) -> PsdSeries {
    let mut m = s.clone();
    let per_day = 96usize;
    let n_bins = m.n_bins;
    for r in first_eval_day * per_day..m.timestamps_ms.len() {
        for b in 0..n_bins {
            m.db[r * n_bins + b] = f32::NAN;
        }
    }
    m
}

fn gate_opts(reps: usize) -> GateOptions {
    GateOptions {
        alpha: ALPHA,
        reps,
        threads: 1,
        ..Default::default()
    }
}

#[test]
fn tuning_stage_refuses_evaluation_values() {
    // 64 일 전체(평가 구간에 값이 있다): 튜닝 단계는 시작 전에 거부해야 한다.
    let s = noisy_series(64, 5);
    let err = protocol::tune(&s, &gate_opts(10))
        .err()
        .expect("tuning must refuse");
    assert!(
        err.starts_with("REJECT: tuning stage found a valid evaluation value"),
        "{err}"
    );
}

#[test]
fn holiday_report_lists_dates_hash_and_out_of_range_days() {
    use wavemanta_core::delta::series::days_from_civil;
    let s = noisy_series(14, 9);
    let inside = days_from_civil(2026, 1, 7);
    let outside = days_from_civil(2019, 1, 1);
    let mut opts = gate_opts(10);
    // 목록은 정렬되어야 한다(격자가 확인한다)
    opts.holidays = vec![outside, inside];
    let r = protocol::run(&s, &opts).expect("run returns a report");
    let h = &r.json["grid"]["holidays"];
    assert_eq!(h["count"], 2);
    assert_eq!(h["dates"], serde_json::json!(["2019-01-01", "2026-01-07"]));
    assert_eq!(h["outside_data_range"], serde_json::json!(["2019-01-01"]));
    assert_eq!(h["sha256_of_list"].as_str().unwrap().len(), 64);
    // 같은 목록은 같은 해시, 다른 목록은 다른 해시
    let mut opts2 = gate_opts(10);
    opts2.holidays = vec![inside];
    let r2 = protocol::run(&s, &opts2).unwrap();
    assert_ne!(
        r2.json["grid"]["holidays"]["sha256_of_list"],
        h["sha256_of_list"]
    );
}

#[test]
fn one_shot_run_refuses_non_synthetic_input() {
    let mut s = noisy_series(64, 6);
    s.source = serde_json::Value::Null;
    let err = protocol::run(&s, &gate_opts(10))
        .err()
        .expect("run must refuse");
    assert!(err.contains("synthetic input only"), "{err}");
}

#[test]
fn holiday_days_map_to_weekend_cells_and_move_the_day_counts() {
    use wavemanta_core::delta::gate::baselines::cell_of;
    // 2026-01-05 (월) 부터 14 일. 2026-01-07(수) 를 공휴일로 두면 그 날의 모든 프레임이 주말 칸이 된다.
    let s = noisy_series(14, 7);
    let plain = Grid::build(&s).unwrap();
    let hol_day = (MS_PER_DAY * 2 + BASE_MS).div_euclid(MS_PER_DAY);
    let hol = Grid::build_with(&s, &[hol_day]).unwrap();
    let d = 2usize;
    assert!(
        !plain.day_is_weekend(d),
        "Wednesday is a weekday without the list"
    );
    assert!(hol.day_is_weekend(d), "listed holiday is an off day");
    for k in hol.day_frames(d) {
        assert_eq!(
            cell_of(hol.hour[k], hol.weekend[k]) % 2,
            1,
            "frame {k} must use a weekend cell"
        );
    }
    // 다른 날은 바뀌지 않는다
    assert!(!hol.day_is_weekend(1) && !hol.day_is_weekend(3));
    // 정렬되지 않은 목록은 거부한다
    assert!(Grid::build_with(&s, &[hol_day + 1, hol_day]).is_err());
}

#[test]
#[ignore = "full tuning grid: run with --release --ignored"]
fn two_stage_run_reproduces_the_one_shot_evaluation() {
    use wavemanta_core::delta::gate::freeze::{FreezeInputs, freeze_record, verify};
    let s = noisy_series(64, 8);
    let opts = gate_opts(200);
    // 한 번에 실행(기준)
    let one = protocol::run(&s, &opts).unwrap();
    // 튜닝: 평가 구간을 가린 파일
    let masked = masked_eval(&s, 36);
    let out = protocol::tune(&masked, &opts).unwrap();
    let rec_bytes = serde_json::to_vec_pretty(&out.record).unwrap();
    let sch_bytes = serde_json::to_vec_pretty(&out.schedules).unwrap();
    let prereg = b"prereg fixture";
    let fz = freeze_record(
        &FreezeInputs {
            prereg,
            tuning: &rec_bytes,
            schedules: &sch_bytes,
            holidays: None,
        },
        "0000000000000000000000000000000000000000",
    );
    // 평가: 전체 파일, 해시 검사 후
    verify(
        &fz,
        &FreezeInputs {
            prereg,
            tuning: &rec_bytes,
            schedules: &sch_bytes,
            holidays: None,
        },
    )
    .unwrap();
    let rec: serde_json::Value = serde_json::from_slice(&rec_bytes).unwrap();
    let sch: serde_json::Value = serde_json::from_slice(&sch_bytes).unwrap();
    let two = protocol::evaluate(&s, &opts, &rec, &sch).unwrap();
    assert_eq!(two.outcome, one.outcome);
    // 평가 단계 보고서에는 "동결 안 됨" 문구와 0절 미구현 항목이 없어야 한다(한 번 실행에는 있다)
    let texts = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap().to_string())
            .collect()
    };
    assert!(
        texts(&one.json["scope"])
            .iter()
            .any(|s| s.starts_with("not frozen"))
    );
    assert!(
        texts(&two.json["scope"])
            .iter()
            .all(|s| !s.starts_with("not frozen"))
    );
    assert!(
        texts(&two.json["not_implemented"])
            .iter()
            .all(|s| !s.starts_with("Section 0"))
    );
    assert_eq!(
        two.json["evaluation"], one.json["evaluation"],
        "evaluation blocks must match"
    );
    assert_eq!(
        two.json["selections"]["T_star"],
        one.json["selections"]["T_star"]
    );
    check_secondary_keys(&one.json);
    check_secondary_keys(&two.json);
    // 학습 구간 값이 하나라도 다른 입력은 평가 단계가 거부한다
    let mut tampered = s.clone();
    tampered.db[5] += 1.0;
    let err = protocol::evaluate(&tampered, &opts, &rec, &sch)
        .err()
        .expect("tampered training value must be rejected");
    assert!(err.contains("pre_eval_sha256"), "{err}");
}

/// 보고서의 S4·S6·S8·S9 키가 주지표와 서로 맞는지 확인한다(한 번 실행과 단계 분리 평가가 같이 쓴다).
fn check_secondary_keys(report: &serde_json::Value) {
    let ev = &report["evaluation"];
    let base = ev["baselines"].as_array().unwrap();
    let f = |v: &serde_json::Value| v.as_f64().unwrap();
    // 구현한 항목은 미구현 목록에 없다
    for t in report["not_implemented"].as_array().unwrap() {
        let t = t.as_str().unwrap();
        assert!(
            !["S4 ", "S6 ", "S8 ", "S9 "]
                .iter()
                .any(|p| t.starts_with(p)),
            "{t}"
        );
    }
    // S4: α 가 커지면 M 이 줄지 않는다
    let s4 = ev["S4_M_at_other_alpha"].as_array().unwrap();
    assert_eq!(s4.len(), 2);
    assert_eq!(f(&s4[0]["alpha"]), 1e-4);
    assert_eq!(f(&s4[1]["alpha"]), 1e-2);
    for (b, row) in base.iter().enumerate() {
        assert_eq!(s4[0]["baselines"][b]["baseline"], row["baseline"]);
        let (lo, mid, hi) = (
            f(&s4[0]["baselines"][b]["M"]),
            f(&row["M"]),
            f(&s4[1]["baselines"][b]["M"]),
        );
        assert!(
            lo <= mid + 1e-12 && mid <= hi + 1e-12,
            "{b}: {lo} {mid} {hi}"
        );
    }
    // S8: 상수가 60 · 4 로 들어갔다
    let s8 = &ev["S8_b0_clutter_literal_constants"];
    assert_eq!(s8["P_tile_frames"], 60);
    assert_eq!(s8["L"], 4);
    assert!(f(&s8["M"]).is_finite());
    // S9: 점 추정은 T* 와 두 B0 의 주지표에서 나온다
    let m_of = |name: &str| f(&base.iter().find(|r| r["baseline"] == name).unwrap()["M"]);
    let t_star = ev["T_star"].as_str().unwrap();
    let m_t = f(&base.iter().find(|r| r["method"] == t_star).unwrap()["M"]);
    let s9 = &ev["S9_evaluation_window_maximum"];
    let want = m_t - m_of("B0-static").max(m_of("B0-clutter"));
    assert!((f(&s9["difference"]) - want).abs() < 1e-12);
    assert!(f(&s9["ci95"][0]) <= f(&s9["ci95"][1]));
    assert_eq!(s9["decision_power"], "none");
    // S6: 차원마다 등급이 사건을 나누고, 사건 수로 가중한 R(s) 는 주지표의 R(s) 와 같다
    let s6 = &ev["S6_exploratory_breakdowns"];
    let total = s6["events_per_snr_total"].as_u64().unwrap();
    let dims = s6["dimensions"].as_array().unwrap();
    assert_eq!(dims.len(), 4);
    for d in dims {
        let classes = d["classes"].as_array().unwrap();
        let n: u64 = classes
            .iter()
            .map(|c| c["n_events_per_snr"].as_u64().unwrap())
            .sum();
        assert_eq!(n, total, "{}", d["dimension"]);
        for (b, row) in base.iter().enumerate() {
            for s in 0..7 {
                let comp: f64 = classes
                    .iter()
                    .filter(|c| c["defined"] == true)
                    .map(|c| {
                        c["n_events_per_snr"].as_u64().unwrap() as f64
                            * f(&c["baselines"][b]["R_by_snr"][s])
                    })
                    .sum::<f64>()
                    / total as f64;
                let r = f(&row["recall_by_snr"][s]["R"]);
                assert!(
                    (comp - r).abs() < 1e-9,
                    "{} b{b} s{s}: {comp} vs {r}",
                    d["dimension"]
                );
            }
        }
    }
}

#[test]
fn input_fingerprint_binds_rows_before_the_evaluation_only() {
    let s = noisy_series(64, 8);
    let per_day = 96usize;
    let eval_start = BASE_MS + 36 * MS_PER_DAY;
    let base = protocol::input_fingerprint(&s, eval_start);
    assert_eq!(base["pre_eval_rows"], 36 * per_day);
    assert_eq!(base["all_rows"], 64 * per_day);
    // 평가 구간을 가린 파일(튜닝 입력)과 전체 파일(평가 입력)의 지문은 같다
    let masked = masked_eval(&s, 36);
    assert_eq!(protocol::input_fingerprint(&masked, eval_start), base);
    // 평가 구간 이전의 마지막 칸이 바뀌면 달라진다
    let mut a = s.clone();
    a.db[36 * per_day * a.n_bins - 1] += 0.5;
    let fa = protocol::input_fingerprint(&a, eval_start);
    assert_ne!(fa["pre_eval_sha256"], base["pre_eval_sha256"]);
    assert_eq!(fa["all_timestamps_sha256"], base["all_timestamps_sha256"]);
    // 평가 구간 이전 칸이 결측으로 바뀌어도 달라진다
    let mut b = s.clone();
    b.db[0] = f32::NAN;
    assert_ne!(
        protocol::input_fingerprint(&b, eval_start)["pre_eval_sha256"],
        base["pre_eval_sha256"]
    );
    // 평가 구간의 첫 칸이 바뀌는 것은 지문에 영향이 없다
    let mut c = s.clone();
    c.db[36 * per_day * c.n_bins] += 0.5;
    assert_eq!(protocol::input_fingerprint(&c, eval_start), base);
    // 격자를 정하는 머리글 항목이 다르면 달라지고, 변환 상한 같은 그 밖의 출처 항목은 영향이 없다
    let mut e = s.clone();
    e.freq_step_hz *= 2.0;
    assert_ne!(
        protocol::input_fingerprint(&e, eval_start)["header"],
        base["header"]
    );
    let mut f = s.clone();
    f.source["value_cutoff_local_date"] = serde_json::json!("2020-09-29");
    assert_eq!(protocol::input_fingerprint(&f, eval_start), base);
    // 프레임 격자(행 시각)가 다르면 달라진다
    let mut d = s.clone();
    d.timestamps_ms.pop();
    d.db.truncate(d.timestamps_ms.len() * d.n_bins);
    let fd = protocol::input_fingerprint(&d, eval_start);
    assert_ne!(fd["all_timestamps_sha256"], base["all_timestamps_sha256"]);
    assert_eq!(fd["pre_eval_sha256"], base["pre_eval_sha256"]);
}

#[test]
fn evaluation_refuses_a_holiday_list_that_differs_from_the_tuning_record() {
    let s = noisy_series(64, 8);
    let mut opts = gate_opts(200);
    opts.holidays = vec![BASE_MS / MS_PER_DAY + 2];
    // 튜닝 기록 흉내: 옵션(휴일 수 포함)은 같고 휴일 목록의 해시만 다르다
    let rec = serde_json::json!({
        "stage": "tuning",
        "eval_values_loaded": false,
        "options": {
            "alpha": opts.alpha,
            "bootstrap_reps": opts.reps,
            "quant_step_db": opts.quant_step_db,
            "holiday_days": 1,
        },
        "grid": {"holidays": {"sha256_of_list": "0000"}},
    });
    let err = protocol::evaluate(&s, &opts, &rec, &serde_json::json!({}))
        .err()
        .expect("a different holiday list must be rejected");
    assert!(err.contains("holiday list differs"), "{err}");
}

#[test]
fn freeze_check_rejects_missing_record_and_changed_files() {
    use wavemanta_core::delta::gate::freeze::{FreezeInputs, freeze_record, verify};
    let inp = |tuning: &'static [u8]| FreezeInputs {
        prereg: b"p",
        tuning,
        schedules: b"sch",
        holidays: None,
    };
    // 동결 기록 없음
    let none = serde_json::json!({});
    assert!(
        verify(&none, &inp(b"t"))
            .unwrap_err()
            .contains("no freeze record")
    );
    // 튜닝 기록이 바뀜
    let fz = freeze_record(&inp(b"t"), "abc");
    assert!(verify(&fz, &inp(b"t")).is_ok());
    let err = verify(&fz, &inp(b"t2")).unwrap_err();
    assert!(err.contains("tuning_record_sha256 differs"), "{err}");
    // 공휴일 파일이 기록과 다르게 주어짐
    let err = verify(
        &fz,
        &FreezeInputs {
            holidays: Some(b"h"),
            ..inp(b"t")
        },
    )
    .unwrap_err();
    assert!(err.contains("no holidays hash"), "{err}");
}

#[test]
fn short_span_is_not_evaluable_before_any_tuning() {
    let s = noisy_series(30, 1);
    let opts = GateOptions {
        alpha: ALPHA,
        reps: 10,
        threads: 1,
        ..Default::default()
    };
    let r = protocol::run(&s, &opts).expect("run returns a report");
    assert_eq!(r.outcome, "NOT EVALUABLE");
    let reason = r.json["reason"].as_str().unwrap();
    assert!(reason.contains("whole local days"), "{reason}");
}

#[test]
fn allocation_and_inner_folds_for_64_days() {
    let s = noisy_series(64, 2);
    let g = Grid::build(&s).unwrap();
    assert_eq!(g.n_days, 64);
    let a = window::allocate(g.n_days as u32).unwrap();
    assert_eq!((a.train, a.eval), (35, 28));
    let folds = window::inner_folds(a.train).unwrap();
    assert_eq!(folds.len(), 1);
    assert_eq!((folds[0].val_start, folds[0].val_end), (28, 35));
}

#[test]
fn b0_static_pipeline_on_noise_has_known_properties() {
    let s = noisy_series(64, 3);
    let g = Grid::build(&s).unwrap();
    let a = window::allocate(g.n_days as u32).unwrap();
    let prep = protocol::prepare(
        &g,
        0..a.train as usize,
        a.eval_start() as usize..a.eval_end() as usize,
        &EVAL_SEEDS,
        &SNR_BASE_DB,
    )
    .unwrap();
    // 날짜 전부 유효(무결측), 사건 수는 날짜당 약 24 시간 × 5 시드
    assert_eq!(prep.valid_days.len(), 28);
    let drops = prep.drops();
    assert!(drops.kept > 28 * 24 * 5 / 2, "{drops:?}");

    let out = protocol::score_method(&g, &prep, &Method::B0 { scale: Scale::Mad }, ALPHA);
    let p = &out.point;
    // 실현 오경보율은 α 를 넘지 않는다(τ 는 α 이하가 되도록 고른 관측 값)
    assert!(p.far_realised <= ALPHA + 1e-12, "{}", p.far_realised);
    assert!(p.tau.is_finite());
    // 재현율은 SNR 에 따라 단조 증가(잡음이 같으므로 큰 주입이 더 잘 잡힌다)
    assert!(p.recall[6] > 0.9, "20 dB recall {:?}", p.recall);
    assert!(p.recall[0] < 0.3, "-10 dB recall {:?}", p.recall);
    for w in p.recall.windows(2) {
        assert!(w[1] + 1e-12 >= w[0], "recall not monotone: {:?}", p.recall);
    }
    let m: f64 = p.recall.iter().sum::<f64>() / 7.0;
    assert!((p.m - m).abs() < 1e-12);
}

/// 64 일 잡음 격자에서 B0-static, 문자 그대로의 B0-clutter 를 평가 구간에서 채점한다(S4·S6·S8 시험의 공통 준비).
fn small_eval() -> (Grid, protocol::Prepared) {
    let s = noisy_series(64, 3);
    let g = Grid::build(&s).unwrap();
    let a = window::allocate(g.n_days as u32).unwrap();
    let prep = protocol::prepare(
        &g,
        0..a.train as usize,
        a.eval_start() as usize..a.eval_end() as usize,
        &EVAL_SEEDS,
        &SNR_BASE_DB,
    )
    .unwrap();
    (g, prep)
}

#[test]
fn s8_literal_clutter_runs_with_p_60_frames_and_l_4() {
    use wavemanta_core::delta::gate::baselines::{clutter_mask, literal_clutter, run_z};
    let (g, prep) = small_eval();
    let tau_learn = 4.5;
    let m = literal_clutter(Scale::Mad, tau_learn, g.dt_ms);
    let z = run_z(&g, &g.x, &prep.fit, &m, prep.run_end);
    // 같은 B0-static 점수에 P = 60, L = 4 를 직접 넣은 마스크와 완전히 같아야 한다
    let z0 = run_z(
        &g,
        &g.x,
        &prep.fit,
        &Method::B0 { scale: Scale::Mad },
        prep.run_end,
    );
    let direct = clutter_mask(
        &z0,
        &g.valid[..prep.run_end * g.j_count],
        g.j_count,
        60,
        tau_learn,
        4,
        g.channelized,
    );
    assert_eq!(z.len(), direct.len());
    assert!(
        z.iter()
            .zip(&direct)
            .all(|(a, b)| a == b || (a.is_nan() && b.is_nan())),
        "literal clutter differs from the mask with P = 60, L = 4"
    );
    // 마스크가 실제로 일어나는 설정이어야 시험이 의미가 있다(P = 59 와는 다르다)
    let other = clutter_mask(
        &z0,
        &g.valid[..prep.run_end * g.j_count],
        g.j_count,
        59,
        tau_learn,
        4,
        g.channelized,
    );
    let masked = |v: &[f64]| v.iter().filter(|x| **x == f64::NEG_INFINITY).count();
    assert!(
        masked(&direct) <= masked(&other),
        "P = 60 masks no more than P = 59"
    );
}

#[test]
fn s4_m_does_not_fall_when_alpha_grows_and_matches_the_primary_at_1e_3() {
    use wavemanta_core::delta::gate::scoring::point;
    use wavemanta_core::delta::gate::secondary::S4_ALPHAS;
    let (g, prep) = small_eval();
    let out = protocol::score_method(&g, &prep, &Method::B0 { scale: Scale::Mad }, ALPHA);
    let lo = point(&out.scored, S4_ALPHAS[0]);
    let mid = point(&out.scored, ALPHA);
    let hi = point(&out.scored, S4_ALPHAS[1]);
    assert_eq!(
        mid.m, out.point.m,
        "alpha 1e-3 must reproduce the primary M"
    );
    assert!(lo.tau >= mid.tau && mid.tau >= hi.tau);
    assert!(
        lo.m <= mid.m + 1e-12 && mid.m <= hi.m + 1e-12,
        "{} {} {}",
        lo.m,
        mid.m,
        hi.m
    );
    assert!(
        lo.m < hi.m,
        "the three alphas should give different M on this grid"
    );
    assert!(hi.far_realised <= S4_ALPHAS[1] + 1e-12);
}

#[test]
#[allow(clippy::type_complexity, clippy::needless_range_loop)]
fn s6_classes_partition_the_events_and_recompose_the_recall() {
    use wavemanta_core::delta::gate::secondary::{class_recall, label_scored_events};
    let (g, prep) = small_eval();
    let out = protocol::score_method(&g, &prep, &Method::B0 { scale: Scale::Mad }, ALPHA);
    let n_snr = SNR_BASE_DB.len();
    let (labels, _cuts) = label_scored_events(
        &g,
        &prep.schedules,
        n_snr,
        &prep.nref,
        &prep.fit.sig_b0[0],
        &out.scored,
    )
    .unwrap();
    assert_eq!(labels.len(), out.scored.events.len());
    let per_snr = labels.len() / n_snr;
    let dims: [(
        usize,
        fn(&wavemanta_core::delta::gate::secondary::EventClass) -> usize,
    ); 4] = [
        (3, |c| c.nref),
        (3, |c| c.sigma),
        (24, |c| c.hour),
        (4, |c| c.ratio),
    ];
    for (n_classes, pick) in dims {
        let lab: Vec<usize> = labels.iter().map(pick).collect();
        let (n, r) = class_recall(&out.scored, out.point.tau, &lab, n_classes);
        assert_eq!(
            n.iter().sum::<usize>(),
            per_snr,
            "classes must partition the events"
        );
        // 등급별 R(s) 를 사건 수로 가중하면 주지표의 R(s) 가 나온다
        for s in 0..n_snr {
            let comp: f64 = (0..n_classes)
                .filter(|&c| n[c] > 0)
                .map(|c| n[c] as f64 * r[c][s])
                .sum::<f64>()
                / per_snr as f64;
            assert!(
                (comp - out.point.recall[s]).abs() < 1e-9,
                "snr {s}: {comp} vs {}",
                out.point.recall[s]
            );
        }
    }
}

// ---- 대조 시험(양성·귀무): 전체 튜닝을 돌리므로 릴리스 빌드에서만 실행한다 ----
//   cargo test --release -p wavemanta-core --test gate_protocol -- --ignored

use wavemanta_core::delta::synth::{SynthConfig, generate};

fn control_series(cfg: SynthConfig) -> PsdSeries {
    generate(&cfg).expect("generator config valid")
}

/// 작은 격자: 64 일, 15 분, 빈 128 개(J = 32).
fn small_control(seed: u64) -> SynthConfig {
    SynthConfig {
        seed,
        days: 64,
        step_minutes: 15,
        n_bins: 128,
        ..SynthConfig::DEFAULT
    }
}

/// 귀무: 일주기·주간·점유·간헐 송신기·drift 없음. 결측과 행·날짜 공통 흔들림은 둔다.
/// 기대(실행 전에 적음): |Δ̂| 가 δ_min 보다 훨씬 작다. §8.2 규칙상 U < δ_min 이면 KILL 이므로 KILL 일 수 있다.
#[test]
#[ignore = "full tuning; release only (about a minute)"]
fn null_control_difference_is_small_and_not_pass() {
    let cfg = SynthConfig {
        busy_bands: 0,
        diurnal_strength: 0.0,
        weekend_factor: 1.0,
        intermittent_channels: 0,
        drift_db_per_day: 0.0,
        ..small_control(7)
    };
    let s = control_series(cfg);
    let r = protocol::run(
        &s,
        &GateOptions {
            alpha: ALPHA,
            reps: 2000,
            threads: 8,
            ..Default::default()
        },
    )
    .unwrap();
    let e = &r.json["evaluation"];
    let d = e["delta_T_minus_S"]["point"].as_f64().unwrap();
    let lo = e["delta_T_minus_S"]["ci95"][0].as_f64().unwrap();
    let hi = e["delta_T_minus_S"]["ci95"][1].as_f64().unwrap();
    println!(
        "NULL delta={d:.4} ci=[{lo:.4}, {hi:.4}] outcome={}",
        r.outcome
    );
    // 단언: |Δ̂| 가 δ_min 보다 훨씬 작고 PASS 가 아니다. 구간이 0 을 반드시 포함해야 한다는 조건은 두지 않는다
    // (처음 세운 기대에 없던 조건이며, 작은 격자에서 구간이 0 을 살짝 벗어날 수 있다).
    assert!(
        d.abs() < DELTA_MIN / 5.0,
        "null |Δ̂| = {} is not far below δ_min",
        d.abs()
    );
    assert_ne!(r.outcome, "PASS");
}

/// 양성: 뾰족한 일주기 레벨 변화(혼잡 대역 바닥 +10 dB, 날카로움 4)만 있고 점유·간헐·drift·주말 효과는 없다.
/// 기대: PASS (L > 0 이고 Δ̂ ≥ 0.05).
#[test]
#[ignore = "full tuning; release only (about a minute)"]
fn positive_control_daily_level_change_passes() {
    let cfg = SynthConfig {
        busy_p: (0.0, 0.0),
        diurnal_rise_db: 10.0,
        diurnal_sharpness: 4,
        intermittent_channels: 0,
        drift_db_per_day: 0.0,
        weekend_factor: 1.0,
        ..small_control(7)
    };
    let s = control_series(cfg);
    let r = protocol::run(
        &s,
        &GateOptions {
            alpha: ALPHA,
            reps: 2000,
            threads: 8,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        r.outcome, "PASS",
        "{}",
        r.json["evaluation"]["delta_T_minus_S"]
    );
}
