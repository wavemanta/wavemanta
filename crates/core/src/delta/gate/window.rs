//! 사전등록 §3 분할, §3 내부 롤링 검증 폴드, §2.4 날짜 유효성, §3 평가 구간 유효성 규칙.
//!
//! 모든 날짜 번호는 앵커(첫 현지 자정) 기준 0 부터 세는 일 번호다.

/// §3: 분석에 필요한 최소 연속 일수 A.
pub const MIN_AVAILABLE_DAYS: u32 = 50;
/// §3: 내부 검증 폴드의 검증 창 길이.
pub const FOLD_DAYS: u32 = 7;
/// §3: 내부 폴드에서 맞춤 구간의 최소 길이.
pub const MIN_FIT_DAYS: u32 = 27;
/// §2.4: 날짜가 채점되려면 타일의 80 % 이상이 유효해야 한다.
pub const VALID_DAY_FRACTION: f64 = 0.8;

/// §3 의 할당 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allocation {
    /// 사용 가능한 연속 일수 A.
    pub available: u32,
    /// 학습 구간 길이 L_tr.
    pub train: u32,
    /// 간격 길이(항상 1).
    pub gap: u32,
    /// 평가 구간 길이 L_ev.
    pub eval: u32,
}

impl Allocation {
    /// 학습 시작 일 번호(0). 간격 일 번호.
    pub fn gap_day(&self) -> u32 {
        self.train
    }

    /// 평가 구간 첫 일 번호.
    pub fn eval_start(&self) -> u32 {
        self.train + self.gap
    }

    pub fn eval_end(&self) -> u32 {
        self.train + self.gap + self.eval
    }
}

/// §3 할당: `L_ev = min(28, A − 36)`, 그다음 `L_tr = min(56, A − 1 − L_ev)`.
pub fn allocate(available: u32) -> Result<Allocation, String> {
    if available < MIN_AVAILABLE_DAYS {
        return Err(format!(
            "only {available} whole local days from the anchor; at least {MIN_AVAILABLE_DAYS} are required (Section 3)"
        ));
    }
    let eval = 28.min(available - 36);
    let train = 56.min(available - 1 - eval);
    Ok(Allocation {
        available,
        train,
        gap: 1,
        eval,
    })
}

/// 내부 롤링 검증 폴드 `m` (1-기반). 날짜 번호는 학습 구간 안의 0 기준이다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerFold {
    pub m: u32,
    /// 맞춤 날짜 `[0, L_tr − 7m − 1)`.
    pub fit_start: u32,
    pub fit_end: u32,
    /// 간격 날짜 `L_tr − 7m − 1`.
    pub gap_day: u32,
    /// 검증 날짜 `[L_tr − 7m, L_tr − 7m + 7)`.
    pub val_start: u32,
    pub val_end: u32,
}

/// §3: `K = min(3, floor((L_tr − 28) / 7))`. K ≥ 1 이어야 한다.
pub fn n_inner_folds(train: u32) -> Result<u32, String> {
    // 28 = 맞춤 최소 27 + 간격 1
    let need = MIN_FIT_DAYS + 1 + FOLD_DAYS;
    if train < need {
        return Err(format!(
            "training window of {train} days gives no inner fold (needs at least {need})"
        ));
    }
    Ok(3.min((train - MIN_FIT_DAYS - 1) / FOLD_DAYS))
}

pub fn inner_folds(train: u32) -> Result<Vec<InnerFold>, String> {
    let k = n_inner_folds(train)?;
    let mut out = Vec::with_capacity(k as usize);
    for m in 1..=k {
        let val_start = train - FOLD_DAYS * m;
        let fit_end = val_start - 1;
        debug_assert!(fit_end >= MIN_FIT_DAYS);
        out.push(InnerFold {
            m,
            fit_start: 0,
            fit_end,
            gap_day: fit_end,
            val_start,
            val_end: val_start + FOLD_DAYS,
        });
    }
    Ok(out)
}

/// §3 평가 구간 유효성: 유효 10일 이상, 그중 평일 7일 이상, 주말·공휴일 3일 이상.
/// 호출자는 `Grid.weekend` 기준으로 센다. 그 칸에는 `--holidays` 목록의 날이 포함되어 있다.
pub fn evaluation_is_evaluable(valid_weekdays: usize, valid_weekend: usize) -> bool {
    valid_weekdays + valid_weekend >= 10 && valid_weekdays >= 7 && valid_weekend >= 3
}

/// §2.4: 날짜의 유효 타일 비율이 80 % 이상인지.
pub fn day_is_valid(valid_tiles: usize, total_tiles: usize) -> bool {
    total_tiles > 0 && valid_tiles as f64 >= VALID_DAY_FRACTION * total_tiles as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocation_matches_section_3_examples() {
        // 문서 예: A = 50 → 35 + 1 + 14, A = 64 → 35 + 1 + 28, A ≥ 85 → 56 + 1 + 28
        let a50 = allocate(50).unwrap();
        assert_eq!((a50.train, a50.gap, a50.eval), (35, 1, 14));
        let a64 = allocate(64).unwrap();
        assert_eq!((a64.train, a64.gap, a64.eval), (35, 1, 28));
        let a85 = allocate(85).unwrap();
        assert_eq!((a85.train, a85.gap, a85.eval), (56, 1, 28));
        let a200 = allocate(200).unwrap();
        assert_eq!((a200.train, a200.eval), (56, 28));
        assert_eq!(a64.eval_start(), 36);
        assert_eq!(a64.eval_end(), 64);
    }

    #[test]
    fn allocation_rejects_short_spans() {
        assert!(allocate(49).is_err());
        assert!(allocate(0).is_err());
    }

    #[test]
    fn inner_fold_count_and_positions() {
        // L_tr = 35 → K = min(3, floor(7/7)) = 1, 검증 날짜 [28, 35), 맞춤 [0, 27), 간격 27
        assert_eq!(n_inner_folds(35).unwrap(), 1);
        let f = inner_folds(35).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].val_start, f[0].val_end), (28, 35));
        assert_eq!((f[0].fit_start, f[0].fit_end, f[0].gap_day), (0, 27, 27));
        // L_tr = 56 → K = min(3, floor(28/7)) = 3
        assert_eq!(n_inner_folds(56).unwrap(), 3);
        let f = inner_folds(56).unwrap();
        assert_eq!(
            f.iter().map(|x| x.val_start).collect::<Vec<_>>(),
            vec![49, 42, 35]
        );
        assert_eq!(f[2].fit_end, 34); // 맞춤 길이 34 ≥ 27
        // L_tr = 40 → K = min(3, floor(12/7)) = 1, 맞춤 길이 27
        assert_eq!(n_inner_folds(40).unwrap(), 1);
        assert!(n_inner_folds(34).is_err());
    }

    #[test]
    fn evaluability_and_day_validity() {
        assert!(evaluation_is_evaluable(20, 8));
        assert!(!evaluation_is_evaluable(6, 8)); // 평일 부족
        assert!(!evaluation_is_evaluable(9, 0)); // 유효 일수 부족
        assert!(!evaluation_is_evaluable(12, 2)); // 주말 부족
        assert!(day_is_valid(8, 10));
        assert!(!day_is_valid(7, 10));
    }
}
