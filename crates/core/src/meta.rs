//! RFUAV 클립별 .xml 메타데이터 읽기·검증.
//!
//! 필드 이름은 HF 데이터셋 설명 기준(datasets/manifests/rfuav.toml):
//! DeviceType, Drone, SerialNumber, DataType, ReferenceSNRLevel, CenterFrequency,
//! SampleRate, IFBandwidth, ScaleFactor.
//! 2026-12-05 YUNZHUO H16 pack1/pack2.xml 로 확인: 루트 `SignalHoundIQFile`, 평평한 구조,
//! CenterFrequency·SampleRate·IFBandwidth 는 Hz. 추가 필드 IQFileName·SampleCount 가 있다.
//! SampleCount 는 원래 녹음(pack*.iq) 기준이며, 배포본은 1초 단위 파일로 쪼개져 있어 파일 크기와 다르다.
//! ScaleFactor(80)의 의미는 미확인이다. 다른 클립의 구조가 다를 수 있어 태그 이름으로 찾는다.

use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ClipMeta {
    pub device_type: Option<String>,
    pub drone: Option<String>,
    pub serial_number: Option<String>,
    pub data_type: Option<String>,
    pub reference_snr_level: Option<String>,
    /// Hz.
    pub center_frequency: Option<f64>,
    /// Hz.
    pub sample_rate: Option<f64>,
    /// Hz.
    pub if_bandwidth: Option<f64>,
    /// 의미 미확인.
    pub scale_factor: Option<f64>,
    pub iq_file_name: Option<String>,
    /// 원래 녹음 전체의 샘플 수(쪼개진 배포 파일 하나의 샘플 수가 아님).
    pub sample_count: Option<f64>,
}

#[derive(Debug)]
pub enum MetaError {
    Xml(String),
    BadNumber { field: &'static str, value: String },
    Missing(&'static str),
    Invalid { field: &'static str, reason: String },
}

impl fmt::Display for MetaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetaError::Xml(e) => write!(f, "metadata XML parse error: {e}"),
            MetaError::BadNumber { field, value } => {
                write!(f, "metadata field {field} is not a number: {value:?}")
            }
            MetaError::Missing(field) => write!(f, "metadata field {field} is missing"),
            MetaError::Invalid { field, reason } => {
                write!(f, "metadata field {field} is invalid: {reason}")
            }
        }
    }
}

impl std::error::Error for MetaError {}

fn find_text(doc: &roxmltree::Document, tag: &str) -> Option<String> {
    doc.descendants()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(tag))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn find_num(
    doc: &roxmltree::Document,
    tag: &str,
    field: &'static str,
) -> Result<Option<f64>, MetaError> {
    match find_text(doc, tag) {
        None => Ok(None),
        Some(v) => v
            .parse::<f64>()
            .map(Some)
            .map_err(|_| MetaError::BadNumber { field, value: v }),
    }
}

impl ClipMeta {
    pub fn parse(xml: &str) -> Result<Self, MetaError> {
        let doc = roxmltree::Document::parse(xml).map_err(|e| MetaError::Xml(e.to_string()))?;
        Ok(Self {
            device_type: find_text(&doc, "DeviceType"),
            drone: find_text(&doc, "Drone"),
            serial_number: find_text(&doc, "SerialNumber"),
            data_type: find_text(&doc, "DataType"),
            reference_snr_level: find_text(&doc, "ReferenceSNRLevel"),
            center_frequency: find_num(&doc, "CenterFrequency", "CenterFrequency")?,
            sample_rate: find_num(&doc, "SampleRate", "SampleRate")?,
            if_bandwidth: find_num(&doc, "IFBandwidth", "IFBandwidth")?,
            scale_factor: find_num(&doc, "ScaleFactor", "ScaleFactor")?,
            iq_file_name: find_text(&doc, "IQFileName"),
            sample_count: find_num(&doc, "SampleCount", "SampleCount")?,
        })
    }

    /// V0.1 처리에 꼭 필요한 값만 검증한다: 샘플레이트가 있고 유한한 양수여야 한다.
    pub fn validate(&self) -> Result<(), MetaError> {
        let fs = self.sample_rate.ok_or(MetaError::Missing("SampleRate"))?;
        if !(fs.is_finite() && fs > 0.0) {
            return Err(MetaError::Invalid {
                field: "SampleRate",
                reason: format!("{fs} is not a positive finite number"),
            });
        }
        for (field, v) in [
            ("CenterFrequency", self.center_frequency),
            ("IFBandwidth", self.if_bandwidth),
            ("ScaleFactor", self.scale_factor),
        ] {
            if let Some(v) = v
                && !v.is_finite()
            {
                return Err(MetaError::Invalid {
                    field,
                    reason: format!("{v} is not finite"),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFUAV YUNZHUO H16 pack1.xml 원문(2026-12-05 확인).
    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<SignalHoundIQFile Version="1.0">
    <DeviceType>USRPX310</DeviceType>
    <Drone>YUNZHUO H16</Drone>
    <SerialNumber>00047</SerialNumber>
    <DataType>Complex Float</DataType>
    <ReferenceSNRLevel>22</ReferenceSNRLevel>
    <CenterFrequency>2440000000.000</CenterFrequency>
    <SampleRate>100000000</SampleRate>
    <IFBandwidth>100000000</IFBandwidth>
    <ScaleFactor>80</ScaleFactor>
    <IQFileName>pack1.iq</IQFileName>
    <SampleCount>100000000</SampleCount>
</SignalHoundIQFile>"#;

    #[test]
    fn nested_fields_are_found() {
        let m = ClipMeta::parse("<R><P><SampleRate> 1e6 </SampleRate></P></R>").unwrap();
        assert_eq!(m.sample_rate, Some(1e6));
    }

    #[test]
    fn parses_rfuav_file() {
        let m = ClipMeta::parse(SAMPLE).unwrap();
        assert_eq!(m.drone.as_deref(), Some("YUNZHUO H16"));
        assert_eq!(m.serial_number.as_deref(), Some("00047"));
        assert_eq!(m.center_frequency, Some(2.44e9));
        assert_eq!(m.sample_rate, Some(100e6));
        assert_eq!(m.if_bandwidth, Some(100e6));
        assert_eq!(m.sample_count, Some(100e6));
        assert_eq!(m.iq_file_name.as_deref(), Some("pack1.iq"));
        m.validate().unwrap();
    }

    #[test]
    fn missing_sample_rate_fails_validation() {
        let m = ClipMeta::parse("<R><Drone>x</Drone></R>").unwrap();
        assert!(matches!(
            m.validate(),
            Err(MetaError::Missing("SampleRate"))
        ));
    }

    #[test]
    fn non_numeric_is_reported() {
        let e = ClipMeta::parse("<R><SampleRate>fast</SampleRate></R>").unwrap_err();
        assert!(matches!(
            e,
            MetaError::BadNumber {
                field: "SampleRate",
                ..
            }
        ));
    }
}
