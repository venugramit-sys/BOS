use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use rquickjs::class::{JsClass, Readable, Trace, Tracer};
use rquickjs::function::{Opt, Rest, This};
use rquickjs::{Class, Constructor, Ctx, Exception, FromJs, Function, IntoJs, JsLifetime, Object, Result, Value};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BosDecimal {
    val: Decimal,
}

impl BosDecimal {
    pub(crate) fn new_val(val: Decimal) -> Self {
        Self { val }
    }

    #[allow(dead_code)]
    pub(crate) fn into_decimal(self) -> Decimal {
        self.val
    }
}

fn format_decimal(val: Decimal) -> String {
    let normalized = val.normalize();
    if normalized.is_zero() {
        "0".to_string()
    } else {
        normalized.to_string()
    }
}

pub(crate) fn parse_js_decimal<'js>(ctx: &Ctx<'js>, val: &Value<'js>) -> Result<Decimal> {
    if let Ok(cls) = Class::<BosDecimal>::from_value(val) {
        return Ok(cls.borrow().val);
    }
    if val.is_null() || val.is_undefined() {
        return Ok(Decimal::ZERO);
    }
    if let Some(i) = val.as_int() {
        return Ok(Decimal::from(i));
    }
    if let Some(f) = val.as_float() {
        if !f.is_finite() {
            return Err(Exception::throw_range(
                ctx,
                "BosDecimal cannot represent non-finite numbers (NaN or Infinity)",
            ));
        }
        if f == 0.0 {
            return Ok(Decimal::ZERO);
        }
        if let Ok(d) = Decimal::try_from(f) {
            return Ok(d);
        }
        let s = format!("{f}");
        if let Ok(d) = Decimal::from_scientific(&s).or_else(|_| Decimal::from_str(&s)) {
            return Ok(d);
        }
        return Err(Exception::throw_range(
            ctx,
            &format!("Number '{}' is outside BosDecimal range", f),
        ));
    }
    if let Some(bi) = val.as_big_int() {
        if let Ok(i) = bi.clone().to_i64() {
            return Ok(Decimal::from(i));
        }
        let to_str: Function<'_> = ctx.eval("(v) => v.toString()")?;
        let s: String = to_str.call((val.clone(),))?;
        return Decimal::from_str(s.trim()).map_err(|_| {
            Exception::throw_range(ctx, &format!("BigInt '{}' is outside BosDecimal range", s))
        });
    }
    if let Some(js_str) = val.as_string() {
        let raw = js_str.to_string()?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Decimal::ZERO);
        }
        if let Ok(d) = Decimal::from_str(trimmed) {
            return Ok(d);
        }
        if (trimmed.contains('e') || trimmed.contains('E'))
            && let Ok(d) = Decimal::from_scientific(trimmed)
        {
            return Ok(d);
        }
        return Err(Exception::throw_range(
            ctx,
            &format!("Invalid decimal string '{}'", trimmed),
        ));
    }
    if let Some(b) = val.as_bool() {
        return Ok(if b { Decimal::ONE } else { Decimal::ZERO });
    }
    Ok(Decimal::ZERO)
}

impl<'js> Trace<'js> for BosDecimal {
    fn trace<'a>(&self, _tracer: Tracer<'a, 'js>) {}
}

impl<'js> FromJs<'js> for BosDecimal {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        if let Ok(cls) = Class::<BosDecimal>::from_js(ctx, value.clone()) {
            return Ok(*cls.try_borrow()?);
        }
        Ok(Self {
            val: parse_js_decimal(ctx, &value)?,
        })
    }
}

impl<'js> IntoJs<'js> for BosDecimal {
    fn into_js(self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
        Class::instance(ctx.clone(), self).into_js(ctx)
    }
}

unsafe impl<'js> JsLifetime<'js> for BosDecimal {
    type Changed<'to> = BosDecimal;
}

fn bos_decimal_new<'js>(c: Ctx<'js>, val: Opt<Value<'js>>) -> Result<BosDecimal> {
    let dec = match val.0 {
        Some(v) => parse_js_decimal(&c, &v)?,
        None => Decimal::ZERO,
    };
    Ok(BosDecimal::new_val(dec))
}

fn bos_decimal_from<'js>(c: Ctx<'js>, val: Opt<Value<'js>>) -> Result<Value<'js>> {
    match val.0 {
        Some(v) => {
            if Class::<BosDecimal>::from_value(&v).is_ok() {
                return Ok(v);
            }
            let dec = parse_js_decimal(&c, &v)?;
            let inst = Class::instance(c, BosDecimal::new_val(dec))?;
            Ok(inst.into_value())
        }
        None => {
            let inst = Class::instance(c, BosDecimal::new_val(Decimal::ZERO))?;
            Ok(inst.into_value())
        }
    }
}

fn dec_add<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<BosDecimal> {
    let me = this.0.borrow().val;
    let o = parse_js_decimal(&c, &other)?;
    me.checked_add(o)
        .map(BosDecimal::new_val)
        .ok_or_else(|| Exception::throw_range(&c, "Decimal overflow in ctx.decimal.add"))
}

fn dec_sub<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<BosDecimal> {
    let me = this.0.borrow().val;
    let o = parse_js_decimal(&c, &other)?;
    me.checked_sub(o)
        .map(BosDecimal::new_val)
        .ok_or_else(|| Exception::throw_range(&c, "Decimal overflow in ctx.decimal.sub"))
}

fn dec_mul<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<BosDecimal> {
    let me = this.0.borrow().val;
    let o = parse_js_decimal(&c, &other)?;
    me.checked_mul(o)
        .map(BosDecimal::new_val)
        .ok_or_else(|| Exception::throw_range(&c, "Decimal overflow in ctx.decimal.mul"))
}

fn dec_div<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<BosDecimal> {
    let me = this.0.borrow().val;
    let o = parse_js_decimal(&c, &other)?;
    if o.is_zero() {
        return Err(Exception::throw_message(&c, "Division by zero in ctx.decimal"));
    }
    me.checked_div(o)
        .map(BosDecimal::new_val)
        .ok_or_else(|| Exception::throw_range(&c, "Decimal overflow in ctx.decimal.div"))
}

fn dec_round<'js>(this: This<Class<'js, BosDecimal>>, decimals: Opt<Value<'js>>) -> BosDecimal {
    let me = this.0.borrow().val;
    let dp = match decimals.0 {
        Some(v) if !v.is_undefined() && !v.is_null() => {
            if let Some(i) = v.as_int() {
                i.clamp(0, 28) as u32
            } else if let Some(f) = v.as_float() {
                if f.is_finite() {
                    (f.floor() as i64).clamp(0, 28) as u32
                } else {
                    2
                }
            } else {
                2
            }
        }
        _ => 2,
    };
    BosDecimal::new_val(me.round_dp_with_strategy(dp, RoundingStrategy::MidpointAwayFromZero))
}

fn dec_abs<'js>(this: This<Class<'js, BosDecimal>>) -> BosDecimal {
    BosDecimal::new_val(this.0.borrow().val.abs())
}

fn dec_pct<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, pct_val: Value<'js>) -> Result<BosDecimal> {
    let me = this.0.borrow().val;
    let p = parse_js_decimal(&c, &pct_val)?;
    let hundred = Decimal::from(100);
    me.checked_mul(p)
        .and_then(|v| v.checked_div(hundred))
        .map(BosDecimal::new_val)
        .ok_or_else(|| Exception::throw_range(&c, "Decimal overflow in ctx.decimal.pct"))
}

fn dec_clamp<'js>(
    c: Ctx<'js>,
    this: This<Class<'js, BosDecimal>>,
    min_val: Value<'js>,
    max_val: Value<'js>,
) -> Result<BosDecimal> {
    let me = this.0.borrow().val;
    let mn = parse_js_decimal(&c, &min_val)?;
    let mx = parse_js_decimal(&c, &max_val)?;
    Ok(BosDecimal::new_val(if me < mn {
        mn
    } else if me > mx {
        mx
    } else {
        me
    }))
}

fn dec_min<'js>(
    c: Ctx<'js>,
    this: This<Class<'js, BosDecimal>>,
    others: Rest<Value<'js>>,
) -> Result<BosDecimal> {
    let mut cur = this.0.borrow().val;
    for o in others.0 {
        let d = parse_js_decimal(&c, &o)?;
        if d < cur {
            cur = d;
        }
    }
    Ok(BosDecimal::new_val(cur))
}

fn dec_max<'js>(
    c: Ctx<'js>,
    this: This<Class<'js, BosDecimal>>,
    others: Rest<Value<'js>>,
) -> Result<BosDecimal> {
    let mut cur = this.0.borrow().val;
    for o in others.0 {
        let d = parse_js_decimal(&c, &o)?;
        if d > cur {
            cur = d;
        }
    }
    Ok(BosDecimal::new_val(cur))
}

fn dec_cmp<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<i32> {
    let me = this.0.borrow().val;
    let o = parse_js_decimal(&c, &other)?;
    Ok(if me < o {
        -1
    } else if me > o {
        1
    } else {
        0
    })
}

fn dec_eq<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<bool> {
    Ok(this.0.borrow().val == parse_js_decimal(&c, &other)?)
}

fn dec_gt<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<bool> {
    Ok(this.0.borrow().val > parse_js_decimal(&c, &other)?)
}

fn dec_gte<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<bool> {
    Ok(this.0.borrow().val >= parse_js_decimal(&c, &other)?)
}

fn dec_lt<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<bool> {
    Ok(this.0.borrow().val < parse_js_decimal(&c, &other)?)
}

fn dec_lte<'js>(c: Ctx<'js>, this: This<Class<'js, BosDecimal>>, other: Value<'js>) -> Result<bool> {
    Ok(this.0.borrow().val <= parse_js_decimal(&c, &other)?)
}

fn dec_is_zero<'js>(this: This<Class<'js, BosDecimal>>) -> bool {
    this.0.borrow().val.is_zero()
}

fn dec_is_negative<'js>(this: This<Class<'js, BosDecimal>>) -> bool {
    let me = this.0.borrow().val;
    me.is_sign_negative() && !me.is_zero()
}

fn dec_is_positive<'js>(this: This<Class<'js, BosDecimal>>) -> bool {
    let me = this.0.borrow().val;
    me.is_sign_positive() && !me.is_zero()
}

fn dec_to_number<'js>(this: This<Class<'js, BosDecimal>>) -> f64 {
    this.0.borrow().val.to_f64().unwrap_or(0.0)
}

fn dec_to_string<'js>(this: This<Class<'js, BosDecimal>>) -> String {
    format_decimal(this.0.borrow().val)
}

impl<'js> JsClass<'js> for BosDecimal {
    const NAME: &'static str = "BosDecimal";

    type Mutable = Readable;

    fn prototype(ctx: &Ctx<'js>) -> Result<Option<Object<'js>>> {
        let proto = Object::new(ctx.clone())?;
        proto.set("add", Function::new(ctx.clone(), dec_add)?.with_name("add")?)?;
        proto.set("sub", Function::new(ctx.clone(), dec_sub)?.with_name("sub")?)?;
        proto.set("mul", Function::new(ctx.clone(), dec_mul)?.with_name("mul")?)?;
        proto.set("div", Function::new(ctx.clone(), dec_div)?.with_name("div")?)?;
        proto.set("round", Function::new(ctx.clone(), dec_round)?.with_name("round")?)?;
        proto.set("abs", Function::new(ctx.clone(), dec_abs)?.with_name("abs")?)?;
        proto.set("pct", Function::new(ctx.clone(), dec_pct)?.with_name("pct")?)?;
        proto.set("clamp", Function::new(ctx.clone(), dec_clamp)?.with_name("clamp")?)?;
        proto.set("min", Function::new(ctx.clone(), dec_min)?.with_name("min")?)?;
        proto.set("max", Function::new(ctx.clone(), dec_max)?.with_name("max")?)?;
        proto.set("cmp", Function::new(ctx.clone(), dec_cmp)?.with_name("cmp")?)?;
        proto.set("eq", Function::new(ctx.clone(), dec_eq)?.with_name("eq")?)?;
        proto.set("gt", Function::new(ctx.clone(), dec_gt)?.with_name("gt")?)?;
        proto.set("gte", Function::new(ctx.clone(), dec_gte)?.with_name("gte")?)?;
        proto.set("lt", Function::new(ctx.clone(), dec_lt)?.with_name("lt")?)?;
        proto.set("lte", Function::new(ctx.clone(), dec_lte)?.with_name("lte")?)?;
        proto.set("isZero", Function::new(ctx.clone(), dec_is_zero)?.with_name("isZero")?)?;
        proto.set("isNegative", Function::new(ctx.clone(), dec_is_negative)?.with_name("isNegative")?)?;
        proto.set("isPositive", Function::new(ctx.clone(), dec_is_positive)?.with_name("isPositive")?)?;
        proto.set("toNumber", Function::new(ctx.clone(), dec_to_number)?.with_name("toNumber")?)?;
        proto.set("toString", Function::new(ctx.clone(), dec_to_string)?.with_name("toString")?)?;
        proto.set("toJSON", Function::new(ctx.clone(), dec_to_string)?.with_name("toJSON")?)?;
        proto.set("valueOf", Function::new(ctx.clone(), dec_to_string)?.with_name("valueOf")?)?;
        Ok(Some(proto))
    }

    fn constructor(ctx: &Ctx<'js>) -> Result<Option<Constructor<'js>>> {
        let constr = Constructor::new_class::<BosDecimal, _, _>(ctx.clone(), bos_decimal_new)?;
        let from_fn = Function::new(ctx.clone(), bos_decimal_from)?.with_name("from")?;
        constr.set("from", from_fn)?;
        Ok(Some(constr))
    }
}
