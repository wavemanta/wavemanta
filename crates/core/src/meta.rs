//! RFUAV 클립별 .xml 메타데이터 읽기·검증.
//!
//! 필드 이름은 HF 데이터셋 설명 기준(datasets/manifests/rfuav.toml):
//! DeviceType, Drone, SerialNumber, DataType, ReferenceSNRLevel, CenterFrequency,
//! SampleRate, IFBandwidth, ScaleFactor.
//! 실제 파일을 아직 열어 보지 않았으므로 문서 구조(중첩 깊이)와 숫자 단위는 미확인이다.
//! 그래서 태그 이름으로 문서 어디서든 찾고, 숫자는 적힌 값 그대로 보관한다.

use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ClipMeta {
    pub device_type: Option<String>,
    pub drone: Option<String>,
    pub serial_number: Option<String>,
    pub data_type: Option<String>,
    pub reference_snr_level: Option<String>,
    /// 파일에 적힌 값 그대로. 단위 미확인.
    pub center_frequency: Option<f64>,
    /// 파일에 적힌 값 그대로. 단위 미확인.
    pub sample_rate: Option<f64>,
    /// 파일에 적힌 값 그대로. 단위 미확인.
    pub if_bandwidth: Option<f64>,
    pub scale_factor: Option<f64>,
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

    // 실제 RFUAV 파일이 아니라 필드 이름만 맞춘 가상 예시다.
    const SAMPLE: &str = r#"<?xml version="1.0"?>
<Record>
  <DeviceType>Controller</DeviceType>
  <Drone>YUNZHUO H16</Drone>
  <SerialNumber>0001</SerialNumber>
  <DataType>float32</DataType>
  <ReferenceSNRLevel>high</ReferenceSNRLevel>
  <Params>
    <CenterFrequency>2440000000</CenterFrequency>
    <SampleRate>100000000</SampleRate>
    <IFBandwidth> 100e6 </IFBandwidth>
    <ScaleFactor>1</ScaleFactor>
  </Params>
</Record>"#;

    #[test]
    fn parses_nested_fields() {
        let m = ClipMeta::parse(SAMPLE).unwrap();
        assert_eq!(m.drone.as_deref(), Some("YUNZHUO H16"));
        assert_eq!(m.sample_rate, Some(100e6));
        assert_eq!(m.if_bandwidth, Some(100e6));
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
