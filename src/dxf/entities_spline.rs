use super::entities::Entity;
use super::entities_parse::{common, finite_z, prop_i64};
use super::stream::Pair;
use super::{DxfError, MAX_SPLINE_CTRL, MAX_SPLINE_KNOTS};

pub(super) fn parse_spline(props: &[Pair<'_>]) -> Result<Option<Entity>, DxfError> {
    let c = common(props);
    let degree = prop_i64(props, 71).unwrap_or(3).clamp(0, 64) as usize;
    let mut knots = Vec::new();
    let mut ctrl = Vec::new();
    let mut weights = Vec::new();
    let mut fit = Vec::new();
    for p in props {
        match p.code {
            40 => {
                if knots.len() >= MAX_SPLINE_KNOTS {
                    return Err(DxfError::LimitExceeded);
                }
                knots.push(p.val.as_f64().unwrap_or(0.0));
            }
            41 => {
                if weights.len() >= MAX_SPLINE_CTRL {
                    return Err(DxfError::LimitExceeded);
                }
                let Some(weight) = p.val.as_f64().filter(|w| w.is_finite() && *w > 0.0) else {
                    return Ok(None);
                };
                weights.push(weight);
            }
            10 => {
                if ctrl.len() >= MAX_SPLINE_CTRL {
                    return Err(DxfError::LimitExceeded);
                }
                ctrl.push([p.val.as_f64().unwrap_or(0.0), 0.0, 0.0]);
            }
            20 => {
                if let Some(point) = ctrl.last_mut() {
                    point[1] = p.val.as_f64().unwrap_or(0.0);
                }
            }
            30 => {
                if let Some(point) = ctrl.last_mut() {
                    point[2] = finite_z(p.val.as_f64());
                }
            }
            11 => {
                if fit.len() >= MAX_SPLINE_CTRL {
                    return Err(DxfError::LimitExceeded);
                }
                fit.push([p.val.as_f64().unwrap_or(0.0), 0.0, 0.0]);
            }
            21 => {
                if let Some(point) = fit.last_mut() {
                    point[1] = p.val.as_f64().unwrap_or(0.0);
                }
            }
            31 => {
                if let Some(point) = fit.last_mut() {
                    point[2] = finite_z(p.val.as_f64());
                }
            }
            _ => {}
        }
    }
    if ctrl.iter().flatten().any(|v| !v.is_finite()) {
        return Ok(None);
    }
    Ok(Some(Entity::Spline { c, degree, knots, ctrl, weights, fit }))
}
