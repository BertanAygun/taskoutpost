use chrono::NaiveDate;

use crate::schedule::{Interval, MAX_INTERVAL, Recurrence, RecurringMode, Unit, parse_date};

/// Due date phrase found in task entry text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateSpec {
    Omitted,
    Today,
    Tomorrow,
    On(NaiveDate),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Parsed {
    pub title: String,
    pub date: DateSpec,
    pub recurrence: Option<Recurrence>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ParseError {
    EmptyTitle,
    Unsupported,
    InvalidDate,
    InvalidInterval,
}

struct Token<'a> {
    start: usize,
    text: &'a str,
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut result = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        match (character.is_whitespace(), start) {
            (true, Some(begin)) => {
                result.push(Token {
                    start: begin,
                    text: &text[begin..index],
                });
                start = None;
            }
            (false, None) => start = Some(index),
            _ => {}
        }
    }
    if let Some(begin) = start {
        result.push(Token {
            start: begin,
            text: &text[begin..],
        });
    }
    result
}

fn unit(word: &str) -> Option<Unit> {
    match word {
        "day" | "days" => Some(Unit::Day),
        "week" | "weeks" => Some(Unit::Week),
        "month" | "months" => Some(Unit::Month),
        "year" | "years" => Some(Unit::Year),
        _ => None,
    }
}

fn every(word: &str) -> Option<RecurringMode> {
    match word {
        "every" => Some(RecurringMode::Fixed),
        "every!" => Some(RecurringMode::AfterCompletion),
        _ => None,
    }
}

fn looks_like_date(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

fn date_word(word: &str) -> Result<Option<DateSpec>, ParseError> {
    Ok(match word {
        "today" => Some(DateSpec::Today),
        "tomorrow" => Some(DateSpec::Tomorrow),
        _ if looks_like_date(word) => Some(DateSpec::On(
            parse_date(word).ok_or(ParseError::InvalidDate)?,
        )),
        _ => None,
    })
}

enum Clause {
    Date(DateSpec),
    Recurrence(Recurrence),
}

/// Recognizes one schedule clause that ends at `words[end - 1]` and returns it
/// with the number of words it spans.
fn trailing_clause(words: &[String]) -> Result<Option<(Clause, usize)>, ParseError> {
    let Some(last) = words.last() else {
        return Ok(None);
    };
    if let Some(date) = date_word(last)? {
        let connector =
            words.len() >= 2 && matches!(words[words.len() - 2].as_str(), "on" | "starting");
        return Ok(Some((Clause::Date(date), if connector { 2 } else { 1 })));
    }
    let Some(unit) = unit(last) else {
        return Ok(None);
    };
    let before = words
        .len()
        .checked_sub(2)
        .map(|index| words[index].as_str());
    if let Some(mode) = before.and_then(every) {
        let interval = Interval { count: 1, unit };
        return Ok(Some((Clause::Recurrence(Recurrence { mode, interval }), 2)));
    }
    let Some(number) = before.filter(|word| word.bytes().all(|byte| byte.is_ascii_digit())) else {
        return Ok(None);
    };
    let Some(mode) = words
        .len()
        .checked_sub(3)
        .and_then(|index| every(&words[index]))
    else {
        return Ok(None);
    };
    let count = number
        .parse::<u32>()
        .ok()
        .filter(|count| (1..=MAX_INTERVAL).contains(count))
        .ok_or(ParseError::InvalidInterval)?;
    let interval = Interval { count, unit };
    Ok(Some((Clause::Recurrence(Recurrence { mode, interval }), 3)))
}

/// Deterministically parses entry text into a title and trailing schedule
/// clauses. Unrecognized schedule-like text is rejected instead of guessed.
pub fn parse(text: &str) -> Result<Parsed, ParseError> {
    let text = text.trim();
    let (quoted_title, rest) = match text.strip_prefix('"') {
        Some(after) => {
            let end = after.find('"').ok_or(ParseError::Unsupported)?;
            (Some(after[..end].trim()), &after[end + 1..])
        }
        None => (None, text),
    };
    let all = tokens(rest);
    let mut words: Vec<String> = all.iter().map(|token| token.text.to_lowercase()).collect();
    let mut date = None;
    let mut recurrence = None;
    while let Some((clause, length)) = trailing_clause(&words)? {
        match clause {
            Clause::Date(value) if date.is_none() => date = Some(value),
            Clause::Recurrence(value) if recurrence.is_none() => recurrence = Some(value),
            _ => return Err(ParseError::Unsupported),
        }
        words.truncate(words.len() - length);
    }
    let title = match quoted_title {
        Some(title) if words.is_empty() => title,
        Some(_) => return Err(ParseError::Unsupported),
        None => {
            if words
                .iter()
                .any(|word| word == "every" || word.starts_with("every!"))
            {
                return Err(ParseError::Unsupported);
            }
            let end = all.get(words.len()).map_or(rest.len(), |token| token.start);
            rest[..end].trim()
        }
    };
    if title.is_empty() {
        return Err(ParseError::EmptyTitle);
    }
    Ok(Parsed {
        title: title.to_owned(),
        date: date.unwrap_or(DateSpec::Omitted),
        recurrence,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Parsed {
        parse(text).expect("parses")
    }

    fn recurring(mode: RecurringMode, count: u32, unit: Unit) -> Option<Recurrence> {
        Some(Recurrence {
            mode,
            interval: Interval { count, unit },
        })
    }

    #[test]
    fn fixed_and_completion_relative_intervals() {
        let fixed = parsed("Clean downstairs every 3 days");
        assert_eq!(fixed.title, "Clean downstairs");
        assert_eq!(fixed.date, DateSpec::Omitted);
        assert_eq!(
            fixed.recurrence,
            recurring(RecurringMode::Fixed, 3, Unit::Day)
        );

        let after = parsed("Water plants EVERY! week");
        assert_eq!(after.title, "Water plants");
        assert_eq!(
            after.recurrence,
            recurring(RecurringMode::AfterCompletion, 1, Unit::Week)
        );
        assert_eq!(
            parsed("Taxes every 1 year").recurrence,
            recurring(RecurringMode::Fixed, 1, Unit::Year)
        );
    }

    #[test]
    fn dates_and_clause_order() {
        let first = parsed("Pay rent every month starting 2027-02-01");
        assert_eq!(first.title, "Pay rent");
        assert_eq!(
            first.date,
            DateSpec::On(parse_date("2027-02-01").expect("date"))
        );
        assert_eq!(
            first.recurrence,
            recurring(RecurringMode::Fixed, 1, Unit::Month)
        );

        let second = parsed("Pay rent tomorrow every 2 months");
        assert_eq!(second.date, DateSpec::Tomorrow);
        assert_eq!(
            second.recurrence,
            recurring(RecurringMode::Fixed, 2, Unit::Month)
        );

        assert_eq!(parsed("Call mom today").date, DateSpec::Today);
        assert_eq!(parsed("Call   mom   on tomorrow").title, "Call   mom");
        assert_eq!(parsed("Buy milk").date, DateSpec::Omitted);
    }

    #[test]
    fn ambiguous_or_duplicate_schedules_are_rejected() {
        for text in [
            "Clean every other day",
            "Clean every 3 days every week",
            "Report today tomorrow",
            "Every weekday standup",
            "Clean every! 2 fortnights",
        ] {
            assert_eq!(parse(text), Err(ParseError::Unsupported), "{text}");
        }
        assert_eq!(
            parse("Clean every 0 days"),
            Err(ParseError::InvalidInterval)
        );
        assert_eq!(
            parse("Clean every 1001 days"),
            Err(ParseError::InvalidInterval)
        );
        assert_eq!(parse("Clean 2027-02-30"), Err(ParseError::InvalidDate));
        assert_eq!(parse("every day"), Err(ParseError::EmptyTitle));
        assert_eq!(parse("   "), Err(ParseError::EmptyTitle));
    }

    #[test]
    fn quoted_titles_are_literal() {
        let quoted = parsed("\"Read every day\" every! 2 days");
        assert_eq!(quoted.title, "Read every day");
        assert_eq!(
            quoted.recurrence,
            recurring(RecurringMode::AfterCompletion, 2, Unit::Day)
        );
        assert_eq!(parsed("\"Plan today\"").date, DateSpec::Omitted);
        assert_eq!(parse("\"Unclosed every day"), Err(ParseError::Unsupported));
        assert_eq!(parse("\"Title\" extra words"), Err(ParseError::Unsupported));
    }
}
