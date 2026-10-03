use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ammonia::{Builder, UrlRelative};
use html5ever::tree_builder::TreeSink;
use scraper::{ElementRef, Html, HtmlTreeSink, Selector};

const MAX_NATIVE_HTML_BYTES: usize = 32 * 1024;
const MAX_NATIVE_DEPTH: usize = 10;
const MAX_NATIVE_IMAGES: usize = 3;
const MAX_DEGRADABLE_STYLE_DEPTH: usize = 6;
const MAX_NATIVE_TABLE_DEPTH: usize = 24;
const MAX_DEGRADABLE_TABLE_ROWS: usize = 4;
const MAX_DEGRADABLE_TABLE_CELLS: usize = 8;
const MAX_TEXT_DOMINANT_HTML_BYTES: usize = 12 * 1024;
const MAX_TEXT_DOMINANT_DEPTH: usize = 16;
const MAX_TEXT_DOMINANT_CHARS: usize = 1_600;
const MIN_STYLED_TEXT_DOMINANT_CHARS: usize = 80;
const MAX_PROJECTED_NOTIFICATION_TABLES: usize = 32;
const MAX_PROJECTED_NOTIFICATION_SOURCE_DEPTH: usize = 48;
const MAX_PROJECTED_NOTIFICATION_IMAGES: usize = 20;
const MAX_PROJECTED_NOTIFICATION_LARGE_IMAGES: usize = 2;
const MAX_PROJECTED_NOTIFICATION_IMAGE_EDGE: f32 = 48.0;
/// Maximum base64 payload accepted for an inline `data:` image URL. Bound
/// keeps a hostile message from injecting a multi-megabyte data URL into the
/// rendered document or WebView memory.
const MAX_INLINE_IMAGE_DATA_URL_BYTES: usize = 6 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MailHtmlStructure {
    PlainEquivalent,
    Native,
    Isolated,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SanitizedMailHtml {
    pub fragment: String,
    pub native_fragment: Option<String>,
    pub has_remote_images: bool,
    pub structure: MailHtmlStructure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MailBodySegmentKind {
    Authored,
    Quoted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MailBodySegmentConfidence {
    High,
    Medium,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MailBodySegmentMetadata {
    pub subject: Option<String>,
    pub sender: Option<String>,
    pub recipient: Option<String>,
    pub sent_at: Option<String>,
}

impl MailBodySegmentMetadata {
    fn is_empty(&self) -> bool {
        self.subject.is_none()
            && self.sender.is_none()
            && self.recipient.is_none()
            && self.sent_at.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SanitizedMailBodySegment {
    pub kind: MailBodySegmentKind,
    pub content: String,
    pub is_html: bool,
    pub structure: MailHtmlStructure,
    pub quote_depth: u8,
    pub confidence: MailBodySegmentConfidence,
    pub quote_metadata: Option<MailBodySegmentMetadata>,
}

#[derive(Debug, PartialEq, Eq)]
struct PlainBodySegment {
    kind: MailBodySegmentKind,
    content: String,
    quote_depth: u8,
    confidence: MailBodySegmentConfidence,
    quote_metadata: Option<MailBodySegmentMetadata>,
}

/// Splits replies into authored and quoted regions without discarding either.
/// Strong provider HTML boundaries are preferred so links, images, and
/// semantic structure survive inside quote cards. Plain alternatives remain
/// the fallback for ambiguous HTML and preserve ordered inline replies.
#[cfg(test)]
pub(crate) fn segment_mail_body(
    body_text: Option<&str>,
    body_html: Option<&str>,
    has_reply_headers: bool,
) -> Vec<SanitizedMailBodySegment> {
    segment_mail_body_with_metadata(body_text, body_html, has_reply_headers, None)
}

pub(crate) fn segment_mail_body_with_metadata(
    body_text: Option<&str>,
    body_html: Option<&str>,
    has_reply_headers: bool,
    parent_metadata: Option<&MailBodySegmentMetadata>,
) -> Vec<SanitizedMailBodySegment> {
    let metadata_chain = parent_metadata
        .cloned()
        .map(Some)
        .into_iter()
        .collect::<Vec<_>>();
    segment_mail_body_with_metadata_chain(body_text, body_html, has_reply_headers, &metadata_chain)
}

pub(crate) fn segment_mail_body_with_metadata_chain(
    body_text: Option<&str>,
    body_html: Option<&str>,
    has_reply_headers: bool,
    metadata_chain: &[Option<MailBodySegmentMetadata>],
) -> Vec<SanitizedMailBodySegment> {
    let parent_metadata = metadata_chain.first().and_then(Option::as_ref);
    let html_segments =
        body_html.and_then(|html| split_html_reply(html, has_reply_headers, parent_metadata));
    let plain_segments = body_text
        .and_then(|text| split_plain_reply(text, has_reply_headers, parent_metadata))
        .map(|segments| {
            segments
                .into_iter()
                .map(|segment| SanitizedMailBodySegment {
                    kind: segment.kind,
                    content: segment.content,
                    is_html: false,
                    structure: MailHtmlStructure::PlainEquivalent,
                    quote_depth: segment.quote_depth,
                    confidence: segment.confidence,
                    quote_metadata: segment.quote_metadata,
                })
                .collect::<Vec<_>>()
        });
    if html_segments.as_ref().is_some_and(|segments| {
        let has_strong_boundary = segments
            .iter()
            .any(|segment| segment.confidence == MailBodySegmentConfidence::High);
        let keeps_all_detected_history = plain_segments
            .as_ref()
            .is_none_or(|plain| segments.len() >= plain.len());
        has_strong_boundary && keeps_all_detected_history
    }) {
        let mut preferred = html_segments.expect("preferred HTML segments were just checked");
        if let Some(plain) = plain_segments.as_ref() {
            for (rich_segment, plain_segment) in preferred.iter_mut().zip(plain) {
                if should_use_plain_authored_segment(rich_segment, plain_segment) {
                    *rich_segment = plain_segment.clone();
                }
            }
        }
        enrich_quote_metadata(&mut preferred, metadata_chain);
        return preferred;
    }

    let mut preferred = plain_segments.or(html_segments).unwrap_or_default();
    enrich_quote_metadata(&mut preferred, metadata_chain);
    preferred
}

fn enrich_quote_metadata(
    segments: &mut [SanitizedMailBodySegment],
    metadata_chain: &[Option<MailBodySegmentMetadata>],
) {
    for segment in segments
        .iter_mut()
        .filter(|segment| segment.kind == MailBodySegmentKind::Quoted && segment.quote_depth > 0)
    {
        let Some(Some(cached)) = metadata_chain.get(usize::from(segment.quote_depth - 1)) else {
            continue;
        };
        segment.quote_metadata = match segment.quote_metadata.take() {
            Some(detected) if quote_metadata_matches_cached(&detected, cached) => {
                merge_quote_metadata(Some(&detected), Some(cached.clone()))
            }
            Some(detected) => Some(detected),
            None => Some(cached.clone()),
        };
    }
}

pub(crate) fn quote_metadata_matches_cached(
    detected: &MailBodySegmentMetadata,
    cached: &MailBodySegmentMetadata,
) -> bool {
    match (
        detected.sender.as_deref().and_then(metadata_email),
        cached.sender.as_deref().and_then(metadata_email),
    ) {
        (Some(detected), Some(cached)) => detected.eq_ignore_ascii_case(&cached),
        _ => true,
    }
}

fn metadata_email(value: &str) -> Option<&str> {
    let value = value.trim();
    let mailbox = value
        .rsplit_once('<')
        .and_then(|(_, tail)| tail.strip_suffix('>'))
        .unwrap_or(value)
        .trim();
    (mailbox.contains('@') && !mailbox.chars().any(char::is_whitespace)).then_some(mailbox)
}

fn should_use_plain_authored_segment(
    rich: &SanitizedMailBodySegment,
    plain: &SanitizedMailBodySegment,
) -> bool {
    rich.kind == MailBodySegmentKind::Authored
        && plain.kind == MailBodySegmentKind::Authored
        && rich.structure == MailHtmlStructure::Isolated
        && !plain.content.trim().is_empty()
        && !analyze_html(&rich.content).has_meaningful_semantics
}

#[derive(Debug, Default, PartialEq, Eq)]
struct HtmlAnalysis {
    max_depth: usize,
    images: usize,
    inline_image_bytes: usize,
    has_meaningful_semantics: bool,
    style_blocks: usize,
    has_styling_hooks: bool,
    tables: usize,
    table_depth: usize,
    max_table_depth: usize,
    table_rows: usize,
    table_cells: usize,
    merged_table_cells: usize,
    has_sizing_layout: bool,
    has_blocking_layout: bool,
    has_text_presentation: bool,
    has_background_attribute: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ProjectionSourceAnalysis {
    tables: usize,
    presentation_tables: usize,
    captions: usize,
    images: usize,
    large_or_unsized_images: usize,
    max_nonempty_cells_per_row: usize,
    small_image_flags: Vec<bool>,
}

pub(crate) fn sanitize_mail_html(source: &str) -> SanitizedMailHtml {
    // Ammonia sanitizes an HTML fragment. Full XHTML email documents can
    // cause a head/title node to be re-parented as plain text before the tag
    // blacklist runs, making the document title visible above the body.
    let source_without_titles = strip_title_elements(source);
    let source = source_without_titles.as_ref();
    let has_remote_images = Arc::new(AtomicBool::new(false));
    let remote_image_flag = Arc::clone(&has_remote_images);
    let mut builder = Builder::default();

    // Complex sender HTML keeps its layout attributes and responsive styles,
    // but remains isolated by the reader iframe's no-script sandbox and CSP.
    builder
        .clean_content_tags(HashSet::from(["script"]))
        .add_tags(&["font", "section", "style"])
        .add_generic_attributes(&[
            "align",
            "background",
            "bgcolor",
            "border",
            "cellpadding",
            "cellspacing",
            "class",
            "data-mine-mail-stationery",
            "dir",
            "height",
            "id",
            "style",
            "valign",
            "width",
        ])
        .add_tag_attributes("a", &["name"])
        .add_tag_attributes("font", &["color", "face", "size"])
        .add_tag_attributes("table", &["role"])
        .url_schemes(HashSet::from(["data", "http", "https", "mailto"]))
        .url_relative(UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer"))
        .strip_comments(true)
        .attribute_filter(move |element, attribute, value| {
            if attribute == "data-mine-mail-stationery"
                && (element != "div" || !matches!(value, "lined" | "grid"))
            {
                return None;
            }
            if (element, attribute) == ("img", "src")
                && is_data_url(value)
                && !is_safe_image_data_url(value)
            {
                return None;
            }
            if (element, attribute) == ("a", "href") && is_data_url(value) {
                return None;
            }
            if matches!((element, attribute), ("img", "src") | (_, "background"))
                && is_remote_url(value)
            {
                remote_image_flag.store(true, Ordering::Relaxed);
            }
            Some(value.into())
        });

    let fragment = builder.clean(source).to_string();
    let lower_fragment = fragment.to_ascii_lowercase();
    let has_remote_css_image = css_has_remote_url(&lower_fragment);
    // Mine Mail stationery is a bounded, sanitizer-validated presentation
    // contract. Native rendering intentionally drops sender style and custom
    // attributes, which would turn short/plain stationery messages back into
    // undecorated text. Keep every valid marker on the isolated path so Inbox,
    // Sent, Outbox, and segmented reply rendering preserve the same paper.
    let has_mine_mail_stationery = [
        r#"data-mine-mail-stationery="lined""#,
        r#"data-mine-mail-stationery="grid""#,
    ]
    .iter()
    .any(|marker| lower_fragment.contains(marker));
    let analysis = analyze_html(&fragment);
    let structural_bytes = fragment.len().saturating_sub(analysis.inline_image_bytes);
    let native_candidate = sanitize_native_mail_html(source);
    let visible_text_chars = visible_text_chars(&native_candidate);
    let source_lower = source.to_ascii_lowercase();
    let has_hard_source_tag = [
        "script", "picture", "form", "input", "button", "select", "textarea", "video", "audio",
        "canvas", "svg", "object", "embed", "iframe",
    ]
    .iter()
    .any(|tag| contains_start_tag(&source_lower, tag));
    let projected_native_candidate = (!has_mine_mail_stationery && !has_hard_source_tag)
        .then(|| {
            project_presentation_notification(
                &fragment,
                &native_candidate,
                &analysis,
                structural_bytes,
                visible_text_chars,
            )
        })
        .flatten();

    let style_dependent_layout = analysis.style_blocks > 0
        && (analysis.has_styling_hooks
            || analysis.max_depth > MAX_DEGRADABLE_STYLE_DEPTH
            || analysis.images > 0);
    let degradable_table = analysis.tables == 1
        && analysis.max_table_depth == 1
        && analysis.table_rows <= MAX_DEGRADABLE_TABLE_ROWS
        && analysis.table_cells <= MAX_DEGRADABLE_TABLE_CELLS
        && analysis.merged_table_cells == 0
        && analysis.style_blocks == 0
        && analysis.has_meaningful_semantics
        && !analysis.has_blocking_layout;
    let table_requires_isolation = analysis.tables > 0 && !degradable_table;
    let layout_requires_isolation =
        analysis.has_blocking_layout || (analysis.has_sizing_layout && !degradable_table);
    // Bounded font face/size, alignment, and indentation can remain on the
    // native surface after the dedicated sanitizer narrows their values. They
    // are still presentation worth preserving, so they must not degrade to the
    // plain-text alternative merely because the surrounding tags are wrappers.
    let has_native_text_presentation = analysis.has_text_presentation;
    // A number of notification and person-to-person templates wrap a few
    // lines of text in styled divs, sometimes with an avatar in a one-row
    // table. Their CSS is ornamental rather than necessary for understanding
    // the message. When the document is tightly bounded, prefer Mine Mail's
    // transparent native reader and discard that sender styling. Larger
    // layouts, image-heavy mail, nested/merged tables, and explicit legacy
    // background attributes still retain iframe isolation.
    let has_bounded_text_table = analysis.tables == 0
        || (analysis.tables == 1
            && analysis.max_table_depth == 1
            && analysis.table_rows <= 2
            && analysis.table_cells <= 4
            && analysis.merged_table_cells == 0);
    let text_dominant_template = has_bounded_text_table
        && analysis.has_meaningful_semantics
        && !analysis.has_background_attribute
        && structural_bytes <= MAX_TEXT_DOMINANT_HTML_BYTES
        && analysis.max_depth <= MAX_TEXT_DOMINANT_DEPTH
        && analysis.images <= 2
        && visible_text_chars > 0
        && visible_text_chars <= MAX_TEXT_DOMINANT_CHARS
        && (analysis.style_blocks == 0
            || (analysis.style_blocks <= 2
                && visible_text_chars >= MIN_STYLED_TEXT_DOMINANT_CHARS));
    let depth_limit = if degradable_table || text_dominant_template {
        MAX_NATIVE_TABLE_DEPTH
    } else {
        MAX_NATIVE_DEPTH
    };

    // Wrapper-only HTML has no presentation worth preserving. Prefer its
    // readable text alternative even when a producer emitted hundreds of
    // nested div/br nodes; wrapper volume alone must never create an iframe.
    let is_plain_equivalent = !analysis.has_meaningful_semantics
        && !has_hard_source_tag
        && analysis.tables == 0
        && !layout_requires_isolation
        && !has_native_text_presentation
        && !style_dependent_layout;
    let structure = if has_mine_mail_stationery {
        MailHtmlStructure::Isolated
    } else if is_plain_equivalent {
        MailHtmlStructure::PlainEquivalent
    } else if projected_native_candidate.is_some() {
        MailHtmlStructure::Native
    } else if has_hard_source_tag
        || (table_requires_isolation && !text_dominant_template)
        || (layout_requires_isolation && !text_dominant_template)
        || (style_dependent_layout && !text_dominant_template)
        || structural_bytes > MAX_NATIVE_HTML_BYTES
        || analysis.max_depth > depth_limit
        || analysis.images > MAX_NATIVE_IMAGES
    {
        MailHtmlStructure::Isolated
    } else if analysis.has_meaningful_semantics || has_native_text_presentation {
        MailHtmlStructure::Native
    } else {
        MailHtmlStructure::PlainEquivalent
    };
    let native_fragment = (structure == MailHtmlStructure::Native)
        .then(|| projected_native_candidate.unwrap_or(native_candidate));

    SanitizedMailHtml {
        fragment,
        native_fragment,
        has_remote_images: has_remote_images.load(Ordering::Relaxed) || has_remote_css_image,
        structure,
    }
}

fn strip_title_elements(source: &str) -> Cow<'_, str> {
    let lower = source.to_ascii_lowercase();
    let mut ranges = Vec::new();
    let mut cursor = 0;

    while let Some(relative_start) = lower[cursor..].find("<title") {
        let start = cursor + relative_start;
        let name_end = start + "<title".len();
        if !lower
            .as_bytes()
            .get(name_end)
            .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b'>')
        {
            cursor = name_end;
            continue;
        }
        let Some(open_end_relative) = lower[name_end..].find('>') else {
            break;
        };
        let content_start = name_end + open_end_relative + 1;
        let Some(close_start_relative) = lower[content_start..].find("</title") else {
            break;
        };
        let close_start = content_start + close_start_relative;
        let Some(close_end_relative) = lower[close_start..].find('>') else {
            break;
        };
        let end = close_start + close_end_relative + 1;
        ranges.push(start..end);
        cursor = end;
    }

    if ranges.is_empty() {
        return Cow::Borrowed(source);
    }
    let removed_bytes = ranges.iter().map(|range| range.len()).sum::<usize>();
    let mut output = String::with_capacity(source.len().saturating_sub(removed_bytes));
    let mut copied_until = 0;
    for range in ranges {
        output.push_str(&source[copied_until..range.start]);
        copied_until = range.end;
    }
    output.push_str(&source[copied_until..]);
    Cow::Owned(output)
}

fn sanitize_native_mail_html(source: &str) -> String {
    sanitize_native_mail_html_with_projection_marker(source, false)
}

fn sanitize_native_mail_html_with_projection_marker(
    source: &str,
    allow_projection_marker: bool,
) -> String {
    let mut image_attributes = HashSet::from(["src", "alt"]);
    if allow_projection_marker {
        image_attributes.insert("data-mine-mail-projected-small");
    }
    let mut builder = Builder::default();
    builder
        .tags(HashSet::from([
            "a",
            "abbr",
            "b",
            "blockquote",
            "br",
            "cite",
            "code",
            "del",
            "div",
            "em",
            "font",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "hr",
            "i",
            "img",
            "kbd",
            "li",
            "mark",
            "ol",
            "p",
            "pre",
            "q",
            "s",
            "samp",
            "small",
            "span",
            "strong",
            "sub",
            "sup",
            "table",
            "tbody",
            "td",
            "tfoot",
            "th",
            "thead",
            "time",
            "tr",
            "u",
            "ul",
            "var",
            "wbr",
            "col",
            "colgroup",
        ]))
        .tag_attributes(HashMap::from([
            ("a", HashSet::from(["href", "name"])),
            ("div", HashSet::from(["align", "style"])),
            ("font", HashSet::from(["face", "size"])),
            ("img", image_attributes),
            ("ol", HashSet::from(["start", "reversed"])),
            ("li", HashSet::from(["value"])),
            ("p", HashSet::from(["align", "style"])),
            ("span", HashSet::from(["style"])),
            ("td", HashSet::from(["colspan", "rowspan", "headers"])),
            (
                "th",
                HashSet::from(["colspan", "rowspan", "headers", "scope"]),
            ),
            ("col", HashSet::from(["span"])),
            ("colgroup", HashSet::from(["span"])),
        ]))
        .generic_attributes(HashSet::from(["dir", "lang", "title"]))
        .clean_content_tags(HashSet::from(["script", "style"]))
        .url_schemes(HashSet::from(["data", "http", "https", "mailto"]))
        .url_relative(UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer"))
        .strip_comments(true)
        .attribute_filter(move |element, attribute, value| {
            if attribute == "align" {
                return normalize_native_alignment(value).map(Cow::Borrowed);
            }
            if attribute == "style" {
                return sanitize_native_text_style(element, value).map(Cow::Owned);
            }
            if (element, attribute) == ("font", "face") && !is_safe_native_font_family(value) {
                return None;
            }
            if (element, attribute) == ("font", "size") && !is_safe_legacy_font_size(value) {
                return None;
            }
            if (element, attribute) == ("img", "src")
                && is_data_url(value)
                && !is_safe_image_data_url(value)
            {
                return None;
            }
            if (element, attribute) == ("img", "data-mine-mail-projected-small")
                && (!allow_projection_marker || value != "true")
            {
                return None;
            }
            if (element, attribute) == ("a", "href") && is_data_url(value) {
                return None;
            }
            Some(value.into())
        });
    builder.clean(source).to_string()
}

fn project_presentation_notification(
    sanitized_fragment: &str,
    native_candidate: &str,
    analysis: &HtmlAnalysis,
    structural_bytes: usize,
    visible_text_chars: usize,
) -> Option<String> {
    // Some transactional notifications use many nested presentation tables for
    // compatibility even though their useful body is short semantic content.
    // Keep this exception narrow so data tables and layout-dependent mail retain
    // the isolated document that preserves their structure.
    if analysis.tables < 2
        || analysis.tables > MAX_PROJECTED_NOTIFICATION_TABLES
        || analysis.max_table_depth < 3
        || analysis.max_depth > MAX_PROJECTED_NOTIFICATION_SOURCE_DEPTH
        || !analysis.has_meaningful_semantics
        || analysis.style_blocks > 0
        || analysis.has_background_attribute
        || analysis.merged_table_cells > 0
        || structural_bytes > MAX_NATIVE_HTML_BYTES
        || visible_text_chars == 0
        || visible_text_chars > MAX_TEXT_DOMINANT_CHARS
    {
        return None;
    }

    let source = analyze_projection_source(sanitized_fragment);
    if source.tables != analysis.tables
        || source.presentation_tables == 0
        || source.presentation_tables.saturating_mul(2) <= source.tables
        || source.captions > 0
        || source.images > MAX_PROJECTED_NOTIFICATION_IMAGES
        || source.large_or_unsized_images > MAX_PROJECTED_NOTIFICATION_LARGE_IMAGES
        || source.max_nonempty_cells_per_row > 2
    {
        return None;
    }

    let projected = build_native_semantic_projection(native_candidate, &source.small_image_flags);
    let projected = sanitize_native_mail_html_with_projection_marker(&projected, true);
    let projected_analysis = analyze_html(&projected);
    let projected_bytes = projected
        .len()
        .saturating_sub(projected_analysis.inline_image_bytes);
    // Projection is accepted only if every reader-visible value survives in the
    // same order. Any parser or sanitizer disagreement falls back to isolation.
    if projected_analysis.tables > 0
        || projected_analysis.style_blocks > 0
        || projected_analysis.has_blocking_layout
        || projected_analysis.has_sizing_layout
        || projected_analysis.max_depth > MAX_NATIVE_DEPTH
        || projected_analysis.images > MAX_PROJECTED_NOTIFICATION_IMAGES
        || projected_bytes > MAX_TEXT_DOMINANT_HTML_BYTES
        || visible_text_signature(&projected) != visible_text_signature(native_candidate)
        || link_signature(&projected) != link_signature(native_candidate)
        || image_signature(&projected) != image_signature(native_candidate)
    {
        return None;
    }
    Some(projected)
}

fn analyze_projection_source(source: &str) -> ProjectionSourceAnalysis {
    let document = Html::parse_fragment(source);
    let table_selector = Selector::parse("table").expect("valid table selector");
    let caption_selector = Selector::parse("table > caption").expect("valid caption selector");
    let row_selector = Selector::parse("tr").expect("valid row selector");
    let image_selector = Selector::parse("img").expect("valid image selector");
    let tables = document.select(&table_selector).count();
    let presentation_tables = document
        .select(&table_selector)
        .filter(|table| {
            table
                .value()
                .attr("role")
                .is_some_and(|role| role.eq_ignore_ascii_case("presentation"))
        })
        .count();
    let captions = document.select(&caption_selector).count();
    let max_nonempty_cells_per_row = document
        .select(&row_selector)
        .map(|row| {
            row.children()
                .filter_map(ElementRef::wrap)
                .filter(|cell| matches!(cell.value().name(), "td" | "th"))
                .filter(|cell| {
                    cell.text().any(|text| !text.trim().is_empty())
                        || cell.select(&image_selector).next().is_some()
                })
                .count()
        })
        .max()
        .unwrap_or_default();
    let small_image_flags = document
        .select(&image_selector)
        .map(|image| {
            let width = image
                .value()
                .attr("width")
                .and_then(parse_projection_image_dimension);
            let height = image
                .value()
                .attr("height")
                .and_then(parse_projection_image_dimension);
            width.is_some_and(|value| value <= MAX_PROJECTED_NOTIFICATION_IMAGE_EDGE)
                && height.is_some_and(|value| value <= MAX_PROJECTED_NOTIFICATION_IMAGE_EDGE)
        })
        .collect::<Vec<_>>();
    let images = small_image_flags.len();
    let large_or_unsized_images = small_image_flags.iter().filter(|small| !**small).count();
    ProjectionSourceAnalysis {
        tables,
        presentation_tables,
        captions,
        images,
        large_or_unsized_images,
        max_nonempty_cells_per_row,
        small_image_flags,
    }
}

fn parse_projection_image_dimension(value: &str) -> Option<f32> {
    let value = value.trim().to_ascii_lowercase();
    let value = value.strip_suffix("px").unwrap_or(&value);
    let parsed = value.parse::<f32>().ok()?;
    parsed.is_finite().then_some(parsed)
}

fn build_native_semantic_projection(source: &str, small_images: &[bool]) -> String {
    let document = Html::parse_fragment(source);
    let root = document.root_element();
    let mut output = String::with_capacity(source.len().min(MAX_TEXT_DOMINANT_HTML_BYTES));
    let mut image_index = 0usize;
    for child in root.children() {
        project_native_node(child, &mut output, small_images, &mut image_index);
    }
    while output.ends_with("<br>") {
        output.truncate(output.len() - "<br>".len());
    }
    output
}

fn project_native_node(
    node: ego_tree::NodeRef<'_, scraper::Node>,
    output: &mut String,
    small_images: &[bool],
    image_index: &mut usize,
) {
    if let Some(text) = node.value().as_text() {
        push_escaped_html_text(output, text);
        return;
    }
    let Some(element) = ElementRef::wrap(node) else {
        for child in node.children() {
            project_native_node(child, output, small_images, image_index);
        }
        return;
    };
    let name = element.value().name();
    match name {
        "table" | "thead" | "tbody" | "tfoot" | "col" | "colgroup" => {
            for child in node.children() {
                project_native_node(child, output, small_images, image_index);
            }
        }
        "tr" | "td" | "th" => {
            for child in node.children() {
                project_native_node(child, output, small_images, image_index);
            }
            push_projection_block_boundary(output);
        }
        "div" => {
            let keep = projected_element_has_attributes(&element, name);
            if keep {
                push_projected_start_tag(output, &element, name, false);
            }
            for child in node.children() {
                project_native_node(child, output, small_images, image_index);
            }
            if keep {
                output.push_str("</div>");
            } else {
                push_projection_block_boundary(output);
            }
        }
        "span" => {
            let keep = projected_element_has_attributes(&element, name);
            if keep {
                push_projected_start_tag(output, &element, name, false);
            }
            for child in node.children() {
                project_native_node(child, output, small_images, image_index);
            }
            if keep {
                output.push_str("</span>");
            }
        }
        "img" => {
            let small = small_images.get(*image_index).copied().unwrap_or(false);
            *image_index += 1;
            push_projected_start_tag(output, &element, name, small);
        }
        "br" | "hr" | "wbr" => push_projected_start_tag(output, &element, name, false),
        "a" | "abbr" | "b" | "blockquote" | "cite" | "code" | "del" | "em" | "font" | "h1"
        | "h2" | "h3" | "h4" | "h5" | "h6" | "i" | "kbd" | "li" | "mark" | "ol" | "p" | "pre"
        | "q" | "s" | "samp" | "small" | "strong" | "sub" | "sup" | "time" | "u" | "ul" | "var" => {
            push_projected_start_tag(output, &element, name, false);
            for child in node.children() {
                project_native_node(child, output, small_images, image_index);
            }
            output.push_str("</");
            output.push_str(name);
            output.push('>');
        }
        _ => {
            for child in node.children() {
                project_native_node(child, output, small_images, image_index);
            }
        }
    }
}

fn projected_element_has_attributes(element: &ElementRef<'_>, name: &str) -> bool {
    element
        .value()
        .attrs()
        .any(|(attribute, _)| projected_attribute_allowed(name, attribute))
}

fn push_projected_start_tag(
    output: &mut String,
    element: &ElementRef<'_>,
    name: &str,
    projected_small_image: bool,
) {
    output.push('<');
    output.push_str(name);
    for (attribute, value) in element.value().attrs() {
        if !projected_attribute_allowed(name, attribute) {
            continue;
        }
        output.push(' ');
        output.push_str(attribute);
        output.push_str("=\"");
        push_escaped_html_attribute(output, value);
        output.push('"');
    }
    if name == "img" && projected_small_image {
        output.push_str(" data-mine-mail-projected-small=\"true\"");
    }
    output.push('>');
}

fn projected_attribute_allowed(element: &str, attribute: &str) -> bool {
    matches!(attribute, "dir" | "lang" | "title")
        || matches!(
            (element, attribute),
            ("a", "href" | "name" | "rel")
                | ("div" | "p" | "span", "align" | "style")
                | ("font", "face" | "size")
                | ("img", "src" | "alt" | "data-mine-mail-projected-small")
                | ("ol", "start" | "reversed")
                | ("li", "value")
        )
}

fn push_projection_block_boundary(output: &mut String) {
    let trimmed = output.trim_end();
    if trimmed.is_empty()
        || trimmed.ends_with("<br>")
        || [
            "</blockquote>",
            "</div>",
            "</h1>",
            "</h2>",
            "</h3>",
            "</h4>",
            "</h5>",
            "</h6>",
            "</li>",
            "</ol>",
            "</p>",
            "</pre>",
            "</ul>",
            "<hr>",
        ]
        .iter()
        .any(|ending| trimmed.ends_with(ending))
    {
        return;
    }
    output.push_str("<br>");
}

fn push_escaped_html_text(output: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            _ => output.push(character),
        }
    }
}

fn push_escaped_html_attribute(output: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            _ => output.push(character),
        }
    }
}

fn visible_text_signature(fragment: &str) -> String {
    Html::parse_fragment(fragment)
        .root_element()
        .text()
        .flat_map(str::chars)
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn link_signature(fragment: &str) -> Vec<(String, String, String)> {
    let document = Html::parse_fragment(fragment);
    let selector = Selector::parse("a").expect("valid link selector");
    document
        .select(&selector)
        .map(|link| {
            (
                link.value().attr("href").unwrap_or_default().to_owned(),
                link.value().attr("name").unwrap_or_default().to_owned(),
                link.text()
                    .flat_map(str::chars)
                    .filter(|character| !character.is_whitespace())
                    .collect(),
            )
        })
        .collect()
}

fn image_signature(fragment: &str) -> Vec<(String, String)> {
    let document = Html::parse_fragment(fragment);
    let selector = Selector::parse("img").expect("valid image selector");
    document
        .select(&selector)
        .map(|image| {
            (
                image.value().attr("src").unwrap_or_default().to_owned(),
                image.value().attr("alt").unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn normalize_native_alignment(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" => Some("left"),
        "center" => Some("center"),
        "right" => Some("right"),
        "justify" => Some("justify"),
        _ => None,
    }
}

fn is_safe_legacy_font_size(value: &str) -> bool {
    matches!(value.trim(), "1" | "2" | "3" | "4" | "5" | "6" | "7")
}

fn is_safe_native_font_family(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value.len() <= 256
        && value.chars().all(|character| {
            character.is_alphanumeric()
                || character.is_whitespace()
                || matches!(character, '-' | '_' | ',' | '\'' | '"')
        })
}

fn normalize_native_font_size(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_lowercase();
    if matches!(
        value.as_str(),
        "xx-small"
            | "x-small"
            | "small"
            | "medium"
            | "large"
            | "x-large"
            | "xx-large"
            | "smaller"
            | "larger"
    ) {
        return Some(value);
    }

    for (unit, minimum, maximum) in [
        ("px", 8.0_f32, 48.0_f32),
        ("pt", 6.0_f32, 36.0_f32),
        ("rem", 0.5_f32, 3.0_f32),
        ("em", 0.5_f32, 3.0_f32),
        ("%", 50.0_f32, 300.0_f32),
    ] {
        let Some(number) = value.strip_suffix(unit) else {
            continue;
        };
        if number.len() > 12 {
            return None;
        }
        let Ok(number) = number.parse::<f32>() else {
            return None;
        };
        if number.is_finite() && (minimum..=maximum).contains(&number) {
            return Some(value);
        }
        return None;
    }
    None
}

fn sanitize_native_text_style(element: &str, style: &str) -> Option<String> {
    let mut declarations = Vec::new();
    for declaration in style.split(';') {
        let Some((property, value)) = declaration.split_once(':') else {
            continue;
        };
        let property = property.trim().to_ascii_lowercase();
        let value = value.trim();
        let normalized = match property.as_str() {
            "font-family" if is_safe_native_font_family(value) => {
                Some(format!("font-family:{value}"))
            }
            "font-size" => {
                normalize_native_font_size(value).map(|value| format!("font-size:{value}"))
            }
            "text-align" if matches!(element, "div" | "p") => {
                normalize_native_alignment(value).map(|value| format!("text-align:{value}"))
            }
            "text-indent"
                if matches!(element, "div" | "p") && value.eq_ignore_ascii_case("2em") =>
            {
                Some("text-indent:2em".to_owned())
            }
            _ => None,
        };
        if let Some(normalized) = normalized {
            declarations.push(normalized);
        }
    }
    (!declarations.is_empty()).then(|| declarations.join(";"))
}

fn analyze_html(fragment: &str) -> HtmlAnalysis {
    let lower = fragment.to_ascii_lowercase();
    let mut analysis = HtmlAnalysis::default();
    let mut offset = 0;
    let mut depth = 0usize;

    while let Some(relative_start) = lower[offset..].find('<') {
        let start = offset + relative_start;
        let Some(relative_end) = lower[start + 1..].find('>') else {
            break;
        };
        let end = start + 1 + relative_end;
        let token = lower[start + 1..end].trim();
        offset = end + 1;

        if token.is_empty() || token.starts_with('!') || token.starts_with('?') {
            continue;
        }
        if token.starts_with('/') {
            let closing_name = token[1..]
                .trim_start()
                .chars()
                .take_while(|character| character.is_ascii_alphanumeric() || *character == '-')
                .collect::<String>();
            if closing_name == "table" {
                analysis.table_depth = analysis.table_depth.saturating_sub(1);
            }
            depth = depth.saturating_sub(1);
            continue;
        }

        let name = token
            .trim_start()
            .chars()
            .take_while(|character| character.is_ascii_alphanumeric() || *character == '-')
            .collect::<String>();
        if name.is_empty() {
            continue;
        }

        if name == "table" {
            analysis.tables += 1;
            analysis.table_depth += 1;
            analysis.max_table_depth = analysis.max_table_depth.max(analysis.table_depth);
        }
        if name == "tr" {
            analysis.table_rows += 1;
        }
        if matches!(name.as_str(), "td" | "th") {
            analysis.table_cells += 1;
            if ["colspan", "rowspan"].iter().any(|attribute| {
                attribute_value(token, attribute).is_some_and(|value| value.trim() != "1")
            }) {
                analysis.merged_table_cells += 1;
            }
        }
        if name == "img" {
            analysis.images += 1;
            if let Some(source) = attribute_value(token, "src")
                && is_data_url(source)
            {
                analysis.inline_image_bytes += source.len();
            }
        }
        if name == "style" {
            analysis.style_blocks += 1;
        }
        if name == "font" {
            analysis.has_text_presentation |= attribute_value(token, "face")
                .is_some_and(is_safe_native_font_family)
                || attribute_value(token, "size").is_some_and(is_safe_legacy_font_size);
        }
        if attribute_value(token, "align")
            .and_then(normalize_native_alignment)
            .is_some()
        {
            analysis.has_text_presentation = true;
        }
        if attribute_value(token, "class").is_some() || attribute_value(token, "id").is_some() {
            analysis.has_styling_hooks = true;
        }
        if is_meaningful_semantic_tag(&name) {
            analysis.has_meaningful_semantics = true;
        }
        if name == "picture" {
            analysis.has_blocking_layout = true;
        }
        if attribute_value(token, "background").is_some()
            || attribute_value(token, "bgcolor").is_some()
        {
            analysis.has_blocking_layout = true;
            analysis.has_background_attribute = true;
        }
        if name != "img" {
            if attribute_value(token, "width").is_some()
                || attribute_value(token, "height").is_some()
            {
                analysis.has_sizing_layout = true;
            }
            if let Some(style) = attribute_value(token, "style") {
                let style = analyze_inline_style(&name, style);
                analysis.has_sizing_layout |= style.has_sizing_layout;
                analysis.has_blocking_layout |= style.has_blocking_layout;
                analysis.has_text_presentation |= style.has_text_presentation;
            }
        }

        if !is_void_tag(&name) && !token.ends_with('/') {
            depth += 1;
            analysis.max_depth = analysis.max_depth.max(depth);
        }
    }

    analysis
}

fn visible_text_chars(fragment: &str) -> usize {
    Html::parse_fragment(fragment)
        .root_element()
        .text()
        .flat_map(str::chars)
        .filter(|character| !character.is_whitespace())
        .count()
}

fn attribute_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut offset = 0;
    while let Some(relative) = tag[offset..].find(name) {
        let start = offset + relative;
        let before = tag[..start].chars().next_back();
        let after = tag[start + name.len()..].chars().next();
        if before.is_some_and(|value| value.is_ascii_alphanumeric() || matches!(value, '-' | '_'))
            || after
                .is_some_and(|value| value.is_ascii_alphanumeric() || matches!(value, '-' | '_'))
        {
            offset = start + name.len();
            continue;
        }
        let rest = tag[start + name.len()..].trim_start();
        let rest = rest.strip_prefix('=')?.trim_start();
        let quote = rest.chars().next()?;
        if matches!(quote, '\'' | '"') {
            let value = &rest[quote.len_utf8()..];
            return value.find(quote).map(|end| &value[..end]);
        }
        let end = rest
            .find(|value: char| value.is_ascii_whitespace() || value == '>')
            .unwrap_or(rest.len());
        return Some(&rest[..end]);
    }
    None
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InlineStyleAnalysis {
    has_sizing_layout: bool,
    has_blocking_layout: bool,
    has_text_presentation: bool,
}

fn analyze_inline_style(element: &str, style: &str) -> InlineStyleAnalysis {
    let mut analysis = InlineStyleAnalysis::default();
    for declaration in style.split(';') {
        let Some((property, value)) = declaration.split_once(':') else {
            continue;
        };
        let property = property.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        if matches!(
            property.as_str(),
            "width" | "min-width" | "max-width" | "height" | "min-height" | "max-height"
        ) {
            analysis.has_sizing_layout = true;
        }
        if matches!(
            property.as_str(),
            "background"
                | "background-color"
                | "background-image"
                | "position"
                | "float"
                | "transform"
                | "grid"
                | "grid-template"
                | "grid-template-columns"
                | "grid-template-rows"
                | "flex"
                | "flex-flow"
        ) || (property == "display"
            && matches!(
                value.as_str(),
                "flex" | "inline-flex" | "grid" | "inline-grid" | "table" | "inline-table"
            ))
        {
            analysis.has_blocking_layout = true;
        }
    }
    analysis.has_text_presentation = sanitize_native_text_style(element, style).is_some();
    analysis
}

fn contains_start_tag(source: &str, tag: &str) -> bool {
    let needle = format!("<{tag}");
    source.match_indices(&needle).any(|(start, _)| {
        source[start + needle.len()..]
            .chars()
            .next()
            .is_some_and(|next| next.is_ascii_whitespace() || matches!(next, '>' | '/'))
    })
}

fn is_meaningful_semantic_tag(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "abbr"
            | "b"
            | "blockquote"
            | "cite"
            | "code"
            | "del"
            | "em"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "i"
            | "img"
            | "kbd"
            | "li"
            | "mark"
            | "ol"
            | "pre"
            | "q"
            | "s"
            | "samp"
            | "small"
            | "strong"
            | "sub"
            | "sup"
            | "time"
            | "u"
            | "ul"
            | "var"
    )
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_remote_url(value: &str) -> bool {
    url::Url::parse(value.trim())
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

fn is_data_url(value: &str) -> bool {
    value
        .trim_start()
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

fn is_safe_image_data_url(value: &str) -> bool {
    let value = value.trim_start();
    let media_type_ok = [
        "data:image/gif;",
        "data:image/jpeg;",
        "data:image/png;",
        "data:image/webp;",
    ]
    .iter()
    .any(|prefix| {
        value
            .get(..prefix.len())
            .is_some_and(|value_prefix| value_prefix.eq_ignore_ascii_case(prefix))
    });
    if !media_type_ok {
        return false;
    }
    // The media-type check above only guards the MIME prefix; also bound the
    // base64 payload so an oversized inline image cannot bloat the rendered
    // document or the WebView.
    let lower = value.to_ascii_lowercase();
    let marker = ";base64,";
    let Some(relative) = lower.find(marker) else {
        return false;
    };
    let payload_start = relative + marker.len();
    value.get(payload_start..).is_some_and(|payload| {
        !payload.is_empty() && payload.len() <= MAX_INLINE_IMAGE_DATA_URL_BYTES
    })
}

/// Scans a lower-cased HTML fragment for remote URLs referenced from CSS:
/// `url(...)` calls with optional whitespace/quotes, `@import "..."` rules,
/// and protocol-relative `//host` targets. The sanitizer keeps `style` and
/// `<style>` content verbatim, so this scan is the only place that decides
/// whether the message loads remote resources through CSS.
fn css_has_remote_url(lower_fragment: &str) -> bool {
    let bytes = lower_fragment.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let (keyword_len, mut cursor) = if bytes[index..].starts_with(b"url(") {
            (4usize, index + 4)
        } else if bytes[index..].starts_with(b"@import") {
            (7usize, index + 7)
        } else {
            index += 1;
            continue;
        };
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor < bytes.len() && matches!(bytes[cursor], b'\'' | b'"') {
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
        }
        if cursor + 2 <= bytes.len()
            && (bytes[cursor..].starts_with(b"http://")
                || bytes[cursor..].starts_with(b"https://")
                || bytes[cursor..].starts_with(b"//"))
        {
            return true;
        }
        index += keyword_len;
    }
    false
}

fn split_plain_reply(
    text: &str,
    has_reply_headers: bool,
    parent_metadata: Option<&MailBodySegmentMetadata>,
) -> Option<Vec<PlainBodySegment>> {
    let lines = text.lines().collect::<Vec<_>>();
    if lines.len() < 2 {
        return None;
    }

    if has_reply_headers
        && let Some(segments) = split_netease_at_wrote_reply(&lines, parent_metadata)
    {
        return Some(segments);
    }

    if let Some(separator) = lines
        .iter()
        .position(|line| is_strong_reply_separator(line))
    {
        let authored = lines[..separator].join("\n").trim().to_owned();
        let (quoted, quote_metadata) = extract_quoted_metadata(&lines[separator + 1..]);
        let has_quoted_body = quoted.iter().any(|line| !line.trim().is_empty());
        if !authored.is_empty() && (has_quoted_body || quote_metadata.is_some()) {
            let mut segments = vec![PlainBodySegment {
                kind: MailBodySegmentKind::Authored,
                content: authored,
                quote_depth: 0,
                confidence: MailBodySegmentConfidence::High,
                quote_metadata: None,
            }];
            append_quoted_history(quoted, 1, quote_metadata, &mut segments);
            if segments.len() > 1 {
                return Some(segments);
            }
        }
    }

    if has_reply_headers && let Some(separator) = find_outlook_header_boundary(&lines) {
        let authored = lines[..separator].join("\n").trim().to_owned();
        let (quoted_lines, quote_metadata) = extract_outlook_metadata(&lines[separator..]);
        let quoted = quoted_lines.join("\n").trim().to_owned();
        if !authored.is_empty() && !quoted.is_empty() {
            return Some(vec![
                PlainBodySegment {
                    kind: MailBodySegmentKind::Authored,
                    content: authored,
                    quote_depth: 0,
                    confidence: MailBodySegmentConfidence::High,
                    quote_metadata: None,
                },
                PlainBodySegment {
                    kind: MailBodySegmentKind::Quoted,
                    content: quoted,
                    quote_depth: 1,
                    confidence: MailBodySegmentConfidence::High,
                    quote_metadata,
                },
            ]);
        }
    }

    split_prefixed_plain_quotes(&lines, has_reply_headers)
}

fn split_netease_at_wrote_reply(
    lines: &[&str],
    parent_metadata: Option<&MailBodySegmentMetadata>,
) -> Option<Vec<PlainBodySegment>> {
    let (separator, intro_metadata) = lines.iter().enumerate().find_map(|(index, line)| {
        parse_netease_at_wrote_metadata(line).map(|metadata| (index, metadata))
    })?;
    let authored = lines[..separator].join("\n").trim().to_owned();
    let quoted = strip_uniform_quote_level(&lines[separator + 1..]);
    if authored.is_empty() || quoted.is_empty() {
        return None;
    }
    let quote_metadata = merge_cached_quote_metadata(parent_metadata, Some(intro_metadata));
    let mut segments = vec![PlainBodySegment {
        kind: MailBodySegmentKind::Authored,
        content: authored,
        quote_depth: 0,
        confidence: MailBodySegmentConfidence::High,
        quote_metadata: None,
    }];
    append_at_wrote_history(quoted, 1, quote_metadata, &mut segments);
    (segments.len() > 1).then_some(segments)
}

fn strip_uniform_quote_level(lines: &[&str]) -> String {
    if lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .all(|line| line.trim_start().starts_with('>'))
    {
        strip_quote_prefix(lines)
    } else {
        lines.join("\n").trim().to_owned()
    }
}

fn append_at_wrote_history(
    mut remaining: String,
    mut depth: u8,
    mut metadata: Option<MailBodySegmentMetadata>,
    segments: &mut Vec<PlainBodySegment>,
) {
    loop {
        let lines = remaining.lines().collect::<Vec<_>>();
        let Some((separator, intro_metadata)) =
            lines.iter().enumerate().find_map(|(index, line)| {
                parse_netease_at_wrote_metadata(line).map(|metadata| (index, metadata))
            })
        else {
            let content = remaining.trim().to_owned();
            if !content.is_empty() {
                segments.push(PlainBodySegment {
                    kind: MailBodySegmentKind::Quoted,
                    content,
                    quote_depth: depth,
                    confidence: MailBodySegmentConfidence::High,
                    quote_metadata: metadata,
                });
            }
            return;
        };

        let current = lines[..separator].join("\n").trim().to_owned();
        if !current.is_empty() {
            segments.push(PlainBodySegment {
                kind: MailBodySegmentKind::Quoted,
                content: current,
                quote_depth: depth,
                confidence: MailBodySegmentConfidence::High,
                quote_metadata: metadata.take(),
            });
        }
        remaining = strip_uniform_quote_level(&lines[separator + 1..]);
        if remaining.is_empty() {
            return;
        }
        depth = depth.saturating_add(1);
        metadata = merge_quote_metadata(None, Some(intro_metadata));
    }
}

fn parse_netease_at_wrote_metadata(line: &str) -> Option<MailBodySegmentMetadata> {
    let line = line.trim();
    let remainder = line.strip_prefix("At ")?.strip_suffix(" wrote:")?;
    let (sent_at, sender) = remainder.split_once(", ")?;
    if !is_netease_reply_timestamp(sent_at)
        || !sender.contains('@')
        || !sender.contains('<')
        || !sender.ends_with('>')
    {
        return None;
    }
    Some(MailBodySegmentMetadata {
        subject: None,
        sender: clean_metadata_value(sender, 360),
        recipient: None,
        sent_at: clean_metadata_value(sent_at, 64),
    })
}

fn is_netease_reply_timestamp(value: &str) -> bool {
    let (date_time, offset) = match value.len() {
        19 => (value, None),
        26 if value.as_bytes().get(19) == Some(&b' ') => (&value[..19], Some(&value[20..])),
        _ => return false,
    };
    let date_time_valid = date_time
        .bytes()
        .enumerate()
        .all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            10 => byte == b' ',
            13 | 16 => byte == b':',
            _ => byte.is_ascii_digit(),
        });
    if !date_time_valid {
        return false;
    }
    offset.is_none_or(|offset| {
        offset.len() == 6
            && matches!(offset.as_bytes()[0], b'+' | b'-')
            && offset.as_bytes()[1..3].iter().all(u8::is_ascii_digit)
            && offset.as_bytes()[3] == b':'
            && offset.as_bytes()[4..6].iter().all(u8::is_ascii_digit)
    })
}

fn merge_quote_metadata(
    preferred: Option<&MailBodySegmentMetadata>,
    detected: Option<MailBodySegmentMetadata>,
) -> Option<MailBodySegmentMetadata> {
    let mut merged = preferred.cloned().unwrap_or_default();
    if let Some(detected) = detected {
        if merged.subject.is_none() {
            merged.subject = detected.subject;
        }
        if merged.sender.is_none() {
            merged.sender = detected.sender;
        }
        if merged.recipient.is_none() {
            merged.recipient = detected.recipient;
        }
        if merged.sent_at.is_none() {
            merged.sent_at = detected.sent_at;
        }
    }
    (!merged.is_empty()).then_some(merged)
}

fn merge_cached_quote_metadata(
    cached: Option<&MailBodySegmentMetadata>,
    detected: Option<MailBodySegmentMetadata>,
) -> Option<MailBodySegmentMetadata> {
    match (cached, detected) {
        (Some(cached), Some(detected)) if quote_metadata_matches_cached(&detected, cached) => {
            merge_quote_metadata(Some(cached), Some(detected))
        }
        (Some(_), Some(detected)) => Some(detected),
        (Some(cached), None) => Some(cached.clone()),
        (None, detected) => detected,
    }
}

fn append_quoted_history(
    lines: &[&str],
    depth: u8,
    metadata: Option<MailBodySegmentMetadata>,
    segments: &mut Vec<PlainBodySegment>,
) {
    let mut remaining = lines;
    let mut current_depth = depth;
    let mut current_metadata = metadata;

    loop {
        let content = remaining.join("\n").trim().to_owned();
        if content.is_empty() {
            if let Some(metadata) = current_metadata.take() {
                segments.push(PlainBodySegment {
                    kind: MailBodySegmentKind::Quoted,
                    content,
                    quote_depth: current_depth,
                    confidence: MailBodySegmentConfidence::High,
                    quote_metadata: Some(metadata),
                });
            }
            return;
        }

        let Some(separator) = remaining
            .iter()
            .position(|line| is_strong_reply_separator(line))
        else {
            segments.push(PlainBodySegment {
                kind: MailBodySegmentKind::Quoted,
                content,
                quote_depth: current_depth,
                confidence: MailBodySegmentConfidence::High,
                quote_metadata: current_metadata,
            });
            return;
        };

        let current = remaining[..separator].join("\n").trim().to_owned();
        if !current.is_empty() {
            segments.push(PlainBodySegment {
                kind: MailBodySegmentKind::Quoted,
                content: current,
                quote_depth: current_depth,
                confidence: MailBodySegmentConfidence::High,
                quote_metadata: current_metadata.take(),
            });
            current_depth = current_depth.saturating_add(1);
        }
        let (nested, nested_metadata) = extract_quoted_metadata(&remaining[separator + 1..]);
        remaining = nested;
        if nested_metadata.is_some() || current_metadata.is_none() {
            current_metadata = nested_metadata;
        }
    }
}

fn is_strong_reply_separator(line: &str) -> bool {
    // Compatibility for Mine Mail replies sent before structured reply MIME.
    // Keep this exact so ordinary prose containing “原邮件” is never hidden.
    if line.trim() == "—— 原邮件 ——" {
        return true;
    }
    let normalized = line
        .trim()
        .trim_matches(|character: char| {
            character.is_ascii_whitespace() || matches!(character, '-' | '_' | '—' | '–')
        })
        .trim()
        .to_lowercase();
    normalized == "回复的原邮件"
        || normalized == "原始邮件"
        || normalized == "original message"
        || normalized == "forwarded message"
        || normalized == "begin forwarded message"
}

fn extract_quoted_metadata<'a>(
    lines: &'a [&'a str],
) -> (&'a [&'a str], Option<MailBodySegmentMetadata>) {
    let mut start = lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .unwrap_or(lines.len());
    if start >= lines.len() {
        return (&lines[start..], None);
    }
    let mut metadata = MailBodySegmentMetadata::default();
    if lines[start].trim_start().starts_with('|') {
        while start < lines.len() && lines[start].trim_start().starts_with('|') {
            parse_table_metadata_line(lines[start], &mut metadata);
            start += 1;
        }
    } else {
        let metadata_start = start;
        while start < lines.len() && !lines[start].trim().is_empty() {
            if !parse_labeled_metadata_line(lines[start], &mut metadata) {
                break;
            }
            start += 1;
        }
        if metadata.is_empty() {
            start = metadata_start;
        }
    }
    if !metadata.is_empty() {
        while start < lines.len() && lines[start].trim().is_empty() {
            start += 1;
        }
    }
    (&lines[start..], (!metadata.is_empty()).then_some(metadata))
}

fn parse_table_metadata_line(line: &str, metadata: &mut MailBodySegmentMetadata) {
    let cells = line
        .trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect::<Vec<_>>();
    if cells.len() < 2 {
        return;
    }
    assign_quote_metadata(metadata, cells[0], &cells[1..].join(" | "));
}

fn parse_labeled_metadata_line(line: &str, metadata: &mut MailBodySegmentMetadata) -> bool {
    let Some((label, value)) = line.split_once([':', '：']) else {
        return false;
    };
    if !is_quote_metadata_label(label) {
        return false;
    }
    assign_quote_metadata(metadata, label, value);
    true
}

fn is_quote_metadata_label(raw_label: &str) -> bool {
    matches!(
        normalized_quote_metadata_label(raw_label).as_str(),
        "主题"
            | "subject"
            | "发件人"
            | "发信人"
            | "from"
            | "收件人"
            | "to"
            | "发送日期"
            | "日期"
            | "时间"
            | "sent"
            | "date"
            | "抄送"
            | "cc"
    )
}

fn normalized_quote_metadata_label(raw_label: &str) -> String {
    raw_label
        .trim()
        .trim_end_matches([':', '：'])
        .trim()
        .to_lowercase()
}

fn assign_quote_metadata(metadata: &mut MailBodySegmentMetadata, raw_label: &str, raw_value: &str) {
    let label = normalized_quote_metadata_label(raw_label);
    let limit = if matches!(label.as_str(), "主题" | "subject") {
        240
    } else {
        360
    };
    let value = clean_metadata_value(raw_value, limit);
    if value.is_none() {
        return;
    }
    match label.as_str() {
        "主题" | "subject" => metadata.subject = value,
        "发件人" | "发信人" | "from" => metadata.sender = value,
        "收件人" | "to" => metadata.recipient = value,
        "发送日期" | "日期" | "时间" | "sent" | "date" => metadata.sent_at = value,
        _ => {}
    }
}

fn clean_metadata_value(value: &str, max_chars: usize) -> Option<String> {
    let value = value
        .chars()
        .filter(|character| !character.is_control() || character.is_whitespace())
        .take(max_chars)
        .collect::<String>();
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn find_outlook_header_boundary(lines: &[&str]) -> Option<usize> {
    lines.iter().enumerate().find_map(|(index, line)| {
        if !has_header_label(line, &["from", "发件人"]) {
            return None;
        }
        let window = &lines[index..lines.len().min(index + 8)];
        let has_destination = window
            .iter()
            .any(|line| has_header_label(line, &["to", "收件人"]));
        let has_subject = window
            .iter()
            .any(|line| has_header_label(line, &["subject", "主题"]));
        (has_destination && has_subject).then_some(index)
    })
}

fn has_header_label(line: &str, labels: &[&str]) -> bool {
    let line = line.trim_start().to_lowercase();
    labels.iter().any(|label| {
        line.strip_prefix(label).is_some_and(|rest| {
            rest.trim_start().starts_with(':') || rest.trim_start().starts_with('：')
        })
    })
}

fn extract_outlook_metadata<'a>(
    lines: &'a [&'a str],
) -> (&'a [&'a str], Option<MailBodySegmentMetadata>) {
    let mut start = 0;
    let mut metadata = MailBodySegmentMetadata::default();
    while start < lines.len() && !lines[start].trim().is_empty() {
        if let Some((label, value)) = lines[start].split_once([':', '：']) {
            assign_quote_metadata(&mut metadata, label, value);
        }
        start += 1;
    }
    while start < lines.len() && lines[start].trim().is_empty() {
        start += 1;
    }
    (&lines[start..], (!metadata.is_empty()).then_some(metadata))
}

fn split_prefixed_plain_quotes(
    lines: &[&str],
    has_reply_headers: bool,
) -> Option<Vec<PlainBodySegment>> {
    let first_quoted = lines.iter().position(|line| quote_depth(line) > 0)?;
    let intro = previous_nonempty(lines, first_quoted).filter(|(_, line)| is_reply_intro(line));
    if !has_reply_headers && intro.is_none() {
        return None;
    }

    let mut quoted = lines
        .iter()
        .map(|line| (!line.trim().is_empty()).then(|| quote_depth(line) > 0))
        .collect::<Vec<_>>();
    if let Some((index, _)) = intro {
        quoted[index] = Some(true);
    }
    for index in 0..quoted.len() {
        if quoted[index].is_some() {
            continue;
        }
        let before = quoted[..index].iter().rev().flatten().next().copied();
        let after = quoted[index + 1..].iter().flatten().next().copied();
        quoted[index] = Some(matches!((before, after), (Some(true), Some(true))));
    }

    let mut segments = Vec::new();
    let mut start = 0;
    while start < lines.len() {
        let is_quoted = quoted[start].unwrap_or(false);
        let mut end = start + 1;
        while end < lines.len() && quoted[end].unwrap_or(false) == is_quoted {
            end += 1;
        }
        let source = &lines[start..end];
        let content = if is_quoted {
            strip_quote_prefix(source)
        } else {
            source.join("\n").trim().to_owned()
        };
        if !content.is_empty() {
            segments.push(PlainBodySegment {
                kind: if is_quoted {
                    MailBodySegmentKind::Quoted
                } else {
                    MailBodySegmentKind::Authored
                },
                content,
                quote_depth: if is_quoted {
                    minimum_quote_depth(source).max(1)
                } else {
                    0
                },
                confidence: MailBodySegmentConfidence::Medium,
                quote_metadata: None,
            });
        }
        start = end;
    }
    let has_authored = segments
        .iter()
        .any(|segment| segment.kind == MailBodySegmentKind::Authored);
    let has_quote = segments
        .iter()
        .any(|segment| segment.kind == MailBodySegmentKind::Quoted);
    (has_authored && has_quote).then_some(segments)
}

fn previous_nonempty<'a>(lines: &'a [&'a str], before: usize) -> Option<(usize, &'a str)> {
    lines[..before]
        .iter()
        .enumerate()
        .rev()
        .find(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| (index, *line))
}

fn is_reply_intro(line: &str) -> bool {
    let lower = line.trim().to_lowercase();
    (lower.starts_with("on ") && lower.ends_with("wrote:"))
        || lower.ends_with("写道：")
        || lower.ends_with("写道:")
}

fn quote_depth(line: &str) -> u8 {
    line.trim_start()
        .chars()
        .take_while(|character| *character == '>')
        .count()
        .min(usize::from(u8::MAX)) as u8
}

fn minimum_quote_depth(lines: &[&str]) -> u8 {
    lines
        .iter()
        .map(|line| quote_depth(line))
        .filter(|depth| *depth > 0)
        .min()
        .unwrap_or(1)
}

fn strip_quote_prefix(lines: &[&str]) -> String {
    let depth = minimum_quote_depth(lines);
    lines
        .iter()
        .map(|line| {
            let mut value = line.trim_start();
            for _ in 0..depth {
                value = value.strip_prefix('>').unwrap_or(value);
            }
            value.strip_prefix(' ').unwrap_or(value)
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

fn split_html_reply(
    source: &str,
    has_reply_headers: bool,
    parent_metadata: Option<&MailBodySegmentMetadata>,
) -> Option<Vec<SanitizedMailBodySegment>> {
    if let Some(segments) = split_mine_mail_forward_html(source, parent_metadata) {
        return Some(segments);
    }

    if let Some((authored, quoted)) = split_outlook_html_suffix(source) {
        return html_segments(
            authored,
            quoted,
            MailBodySegmentConfidence::High,
            merge_quote_metadata(parent_metadata, None),
        );
    }

    let document = Html::parse_fragment(source);
    let strong_selector = Selector::parse(
        ".ntes-mailmaster-quote, .gmail_quote, [id^=\"divRplyFwdMsg\"], blockquote#isReplyContent",
    )
    .expect("static provider quote selector");
    let generic_selector = Selector::parse("blockquote[type=\"cite\"], blockquote")
        .expect("static generic quote selector");
    let mut candidates = document.select(&strong_selector).collect::<Vec<_>>();
    let confidence = if candidates.is_empty() {
        if !has_reply_headers {
            return None;
        }
        candidates = document.select(&generic_selector).collect();
        MailBodySegmentConfidence::Medium
    } else {
        MailBodySegmentConfidence::High
    };
    if candidates.is_empty() {
        return None;
    }

    let candidate_ids = candidates
        .iter()
        .map(|candidate| candidate.id())
        .collect::<HashSet<_>>();
    let outer = candidates
        .into_iter()
        .filter(|candidate| {
            !candidate
                .ancestors()
                .skip(1)
                .any(|ancestor| candidate_ids.contains(&ancestor.id()))
        })
        .collect::<Vec<_>>();
    if outer.is_empty()
        || outer.iter().any(|candidate| {
            candidate.next_siblings().any(|sibling| {
                !candidate_ids.contains(&sibling.id()) && node_has_visible_content(sibling)
            })
        })
    {
        // Inline HTML replies need ordered DOM segmentation. Do not move or
        // hide content when a quote is followed by authored siblings.
        return None;
    }

    let intro = outer.iter().find_map(|candidate| {
        candidate
            .prev_siblings()
            .find(|sibling| node_has_visible_content(*sibling))
            .and_then(|sibling| {
                let element = ElementRef::wrap(sibling)?;
                let text = element.text().collect::<String>();
                parse_netease_at_wrote_metadata(&text).map(|metadata| (sibling.id(), metadata))
            })
    });
    let quote_metadata = merge_cached_quote_metadata(
        parent_metadata,
        intro.as_ref().map(|(_, metadata)| metadata.clone()),
    );

    let quoted = outer
        .iter()
        .map(ElementRef::html)
        .collect::<Vec<_>>()
        .join("\n");
    let mut authored_document = document.clone();
    let sink = HtmlTreeSink::new(authored_document);
    if let Some((intro_id, _)) = intro {
        sink.remove_from_parent(&intro_id);
    }
    for candidate in outer {
        sink.remove_from_parent(&candidate.id());
    }
    authored_document = sink.finish();
    let body_selector = Selector::parse("body").expect("static body selector");
    let authored = authored_document
        .select(&body_selector)
        .next()
        .map(|body| body.inner_html())
        .unwrap_or_else(|| authored_document.root_element().inner_html());
    html_segments(&authored, &quoted, confidence, quote_metadata)
}

fn split_mine_mail_forward_html(
    source: &str,
    parent_metadata: Option<&MailBodySegmentMetadata>,
) -> Option<Vec<SanitizedMailBodySegment>> {
    let document = Html::parse_fragment(source);
    let forward_selector = Selector::parse(".mine-mail-forward").expect("static forward selector");
    let quote_selector = Selector::parse("blockquote").expect("static blockquote selector");
    let forward = document.select(&forward_selector).find(|candidate| {
        !candidate
            .ancestors()
            .skip(1)
            .filter_map(ElementRef::wrap)
            .any(is_quote_container)
    })?;
    if forward
        .next_siblings()
        .any(|sibling| node_has_visible_content(sibling))
    {
        return None;
    }

    let quoted = forward.select(&quote_selector).next()?;
    let mut metadata = MailBodySegmentMetadata::default();
    let mut has_forward_separator = false;
    for child in forward.children() {
        if child.id() == quoted.id() {
            break;
        }
        let Some(element) = ElementRef::wrap(child) else {
            continue;
        };
        let text = element.text().collect::<String>();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            has_forward_separator |= is_strong_reply_separator(line);
            parse_labeled_metadata_line(line, &mut metadata);
        }
    }
    if !has_forward_separator {
        return None;
    }

    let quoted = quoted.inner_html();
    let mut authored_document = document.clone();
    let sink = HtmlTreeSink::new(authored_document);
    sink.remove_from_parent(&forward.id());
    authored_document = sink.finish();
    let body_selector = Selector::parse("body").expect("static body selector");
    let authored = authored_document
        .select(&body_selector)
        .next()
        .map(|body| body.inner_html())
        .unwrap_or_else(|| authored_document.root_element().inner_html());
    let quote_metadata =
        merge_cached_quote_metadata(parent_metadata, (!metadata.is_empty()).then_some(metadata));
    if html_has_visible_content(&quoted) {
        return html_segments(
            &authored,
            &quoted,
            MailBodySegmentConfidence::High,
            quote_metadata,
        );
    }

    let quote_metadata = quote_metadata?;
    if !html_has_visible_content(&authored) {
        return None;
    }
    let authored = sanitize_html_segment(
        MailBodySegmentKind::Authored,
        &authored,
        0,
        MailBodySegmentConfidence::High,
    );
    Some(vec![
        authored,
        SanitizedMailBodySegment {
            kind: MailBodySegmentKind::Quoted,
            content: String::new(),
            is_html: false,
            structure: MailHtmlStructure::PlainEquivalent,
            quote_depth: 1,
            confidence: MailBodySegmentConfidence::High,
            quote_metadata: Some(quote_metadata),
        },
    ])
}

fn is_quote_container(element: ElementRef<'_>) -> bool {
    element.value().name() == "blockquote"
        || element.value().classes().any(|class| {
            matches!(
                class,
                "mine-mail-forward" | "ntes-mailmaster-quote" | "gmail_quote"
            )
        })
        || element
            .value()
            .attr("id")
            .is_some_and(|id| id.to_ascii_lowercase().starts_with("divrplyfwdmsg"))
}

fn split_outlook_html_suffix(source: &str) -> Option<(&str, &str)> {
    let lower = source.to_ascii_lowercase();
    let marker = ["id=\"divrplyfwdmsg", "id='divrplyfwdmsg"]
        .iter()
        .filter_map(|needle| lower.find(needle))
        .min()?;
    let boundary = lower[..marker].rfind('<')?;
    let authored = source[..boundary].trim();
    let quoted = source[boundary..].trim();
    (!authored.is_empty() && !quoted.is_empty()).then_some((authored, quoted))
}

fn node_has_visible_content(node: ego_tree::NodeRef<'_, scraper::Node>) -> bool {
    if let Some(text) = node.value().as_text() {
        return !text.trim().is_empty();
    }
    ElementRef::wrap(node).is_some_and(|element| {
        matches!(element.value().name(), "img" | "table" | "hr")
            || element.text().any(|text| !text.trim().is_empty())
    })
}

fn html_segments(
    authored: &str,
    quoted: &str,
    confidence: MailBodySegmentConfidence,
    quote_metadata: Option<MailBodySegmentMetadata>,
) -> Option<Vec<SanitizedMailBodySegment>> {
    if !html_has_visible_content(authored) || !html_has_visible_content(quoted) {
        return None;
    }
    let authored = sanitize_html_segment(MailBodySegmentKind::Authored, authored, 0, confidence);
    let mut quoted = sanitize_html_segment(MailBodySegmentKind::Quoted, quoted, 1, confidence);
    quoted.quote_metadata = quote_metadata;
    Some(vec![authored, quoted])
}

fn html_has_visible_content(source: &str) -> bool {
    let document = Html::parse_fragment(source);
    document
        .root_element()
        .text()
        .any(|text| !text.trim().is_empty())
        || document
            .select(&Selector::parse("img, table, hr").expect("static visible selector"))
            .next()
            .is_some()
}

fn sanitize_html_segment(
    kind: MailBodySegmentKind,
    source: &str,
    quote_depth: u8,
    confidence: MailBodySegmentConfidence,
) -> SanitizedMailBodySegment {
    let sanitized = sanitize_mail_html(source);
    let (content, structure) = match sanitized.structure {
        MailHtmlStructure::PlainEquivalent => {
            (sanitize_native_mail_html(source), MailHtmlStructure::Native)
        }
        MailHtmlStructure::Native => (
            sanitized
                .native_fragment
                .unwrap_or_else(|| sanitize_native_mail_html(source)),
            MailHtmlStructure::Native,
        ),
        MailHtmlStructure::Isolated => (sanitized.fragment, MailHtmlStructure::Isolated),
    };
    SanitizedMailBodySegment {
        kind,
        content,
        is_html: true,
        structure,
        quote_depth,
        confidence,
        quote_metadata: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_INLINE_IMAGE_DATA_URL_BYTES, MailBodySegmentConfidence, MailBodySegmentKind,
        MailBodySegmentMetadata, MailHtmlStructure, css_has_remote_url, is_safe_image_data_url,
        sanitize_mail_html, segment_mail_body, segment_mail_body_with_metadata,
        segment_mail_body_with_metadata_chain,
    };

    fn wrap_in_presentation_tables(content: &str, depth: usize) -> String {
        let mut source = String::new();
        for _ in 0..depth {
            source
                .push_str(r#"<table role="presentation" width="640"><tbody><tr><td align="left">"#);
        }
        source.push_str(content);
        for _ in 0..depth {
            source.push_str("</td></tr></tbody></table>");
        }
        source
    }

    #[test]
    fn keeps_complex_email_layout_but_removes_active_content_and_dangerous_urls() {
        let result = sanitize_mail_html(
            r#"<style>.mobile { display:none } @media(max-width:600px){.mobile{display:block}}</style>
               <script>window.top.location='https://evil.example'</script>
               <table width="640" style="color:#123"><tr><td class="mobile">Hello</td></tr></table>
               <img src="https://images.example/logo.png" onerror="alert(1)">
               <a href="javascript:alert(2)" onclick="alert(3)">unsafe</a>"#,
        );

        assert!(result.fragment.contains("<style>"));
        assert!(result.fragment.contains("@media"));
        assert!(result.fragment.contains("<table"));
        assert!(result.fragment.contains("style=\"color:#123\""));
        assert!(!result.fragment.contains("<script"));
        assert!(!result.fragment.contains("onerror"));
        assert!(!result.fragment.contains("onclick"));
        assert!(!result.fragment.contains("javascript:"));
        assert!(result.has_remote_images);
        assert_eq!(result.structure, MailHtmlStructure::Isolated);
        assert!(result.native_fragment.is_none());
    }

    #[test]
    fn detects_browser_resolvable_remote_image_spellings() {
        for source in [
            "https:example.invalid/pixel.png",
            "https:/example.invalid/pixel.png",
            r"https:\example.invalid/pixel.png",
            "h&#116;tps:example.invalid/pixel.png",
            "https&#9;:example.invalid/pixel.png",
        ] {
            let result = sanitize_mail_html(&format!(
                r#"<p>Message body.</p><img alt="photo" src="{source}">"#,
            ));
            assert_eq!(result.structure, MailHtmlStructure::Native);
            assert!(result.has_remote_images, "remote image was missed: {source}");
        }
    }

    #[test]
    fn native_html_keeps_semantics_but_drops_sender_styles_and_unsafe_data() {
        let result = sanitize_mail_html(
            r#"<div class="signature"><strong style="color:red">Myo</strong>
               <a href="https://paa.moe" onclick="alert(1)">myo@paa.moe</a>
               <img alt="avatar" width="240" style="width:240px" data-mine-mail-projected-small="true" src="data:image/png;base64,AQID">
               <img alt="unsafe" src="data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="></div>"#,
        );

        assert_eq!(result.structure, MailHtmlStructure::Native);
        assert!(!result.has_remote_images);
        let native = result.native_fragment.expect("native fragment");
        assert!(native.contains("<strong>Myo</strong>"));
        assert!(native.contains("href=\"https://paa.moe\""));
        assert!(native.contains("data:image/png;base64,AQID"));
        assert!(!native.contains("class="));
        assert!(!native.contains("style="));
        assert!(!native.contains("width="));
        assert!(!native.contains("onclick"));
        assert!(!native.contains("image/svg+xml"));
        assert!(!native.contains("data-mine-mail-projected-small"));
    }

    #[test]
    fn bounded_typography_alignment_and_indentation_stay_native() {
        let legacy = sanitize_mail_html(
            r#"<p align="center"><font face="SimSun" size="6">Large centered text</font></p>
               <p><strong>Bold text</strong></p><p align="right">Right aligned text</p>"#,
        );

        assert_eq!(legacy.structure, MailHtmlStructure::Native);
        let native = legacy.native_fragment.expect("native formatted fragment");
        assert!(native.contains("align=\"center\""));
        assert!(native.contains("face=\"SimSun\""));
        assert!(native.contains("size=\"6\""));
        assert!(native.contains("align=\"right\""));

        for source in [
            r#"<p align="right">Right aligned text</p>"#,
            r#"<p><font face="SimSun">Serif text</font></p>"#,
            r#"<p><font size="5">Large text</font></p>"#,
            r#"<p style="font-size:22px">Large text</p>"#,
            r#"<p style="FONT-FAMILY:SimSun; TEXT-ALIGN:center">Centered serif text</p>"#,
            r#"<p style="text-indent:2em">Indented text</p>"#,
        ] {
            assert_eq!(
                sanitize_mail_html(source).structure,
                MailHtmlStructure::Native,
                "bounded text presentation should remain native: {source}"
            );
        }

        let narrowed = sanitize_mail_html(
            r#"<p style="font-size:999px;color:red;text-align:center">Safe text</p>"#,
        );
        let native = narrowed.native_fragment.expect("narrowed native fragment");
        assert!(native.contains("text-align:center"));
        assert!(!native.contains("999px"));
        assert!(!native.contains("color:red"));
    }

    #[test]
    fn remote_css_and_inline_data_image_guards_cover_bounded_variants() {
        for css in [
            "background:url(  'https://tracker.example/pixel')",
            "background:url(\t//tracker.example/pixel)",
            "@import \"https://tracker.example/theme.css\"",
            "@import url(https://tracker.example/theme.css)",
        ] {
            assert!(css_has_remote_url(css), "remote CSS was missed: {css}");
        }
        assert!(!css_has_remote_url(
            "background:url(data:image/png;base64,aqid)"
        ));
        assert!(is_safe_image_data_url("data:image/png;base64,AQID"));

        let oversized = format!(
            "data:image/png;base64,{}",
            "A".repeat(MAX_INLINE_IMAGE_DATA_URL_BYTES + 1)
        );
        assert!(!is_safe_image_data_url(&oversized));
    }

    #[test]
    fn plain_wrappers_use_the_native_text_reader() {
        let result = sanitize_mail_html(r#"<div>Hello there</div><p>A short reply.</p>"#);

        assert_eq!(result.structure, MailHtmlStructure::PlainEquivalent);
        assert!(result.native_fragment.is_none());
    }

    #[test]
    fn wrapper_volume_does_not_turn_plain_equivalent_html_into_an_iframe() {
        let mut source = String::new();
        for _ in 0..48 {
            source.push_str("<div>");
        }
        source.push_str("A long plain message<br>with line breaks");
        for _ in 0..48 {
            source.push_str("</div>");
        }

        let result = sanitize_mail_html(&source);

        assert_eq!(result.structure, MailHtmlStructure::PlainEquivalent);
        assert!(result.native_fragment.is_none());
    }

    #[test]
    fn semantic_element_volume_does_not_turn_long_text_html_into_an_iframe() {
        let mut source = String::new();
        for index in 0..128 {
            source.push_str(&format!(
                r#"<p><strong>Section {index}</strong> contains explanatory text and <a href="https://example.com/{index}">supporting details</a>.</p>"#,
            ));
        }

        let result = sanitize_mail_html(&source);

        assert_eq!(result.structure, MailHtmlStructure::Native);
        let native = result.native_fragment.expect("native long-form message");
        assert_eq!(native.matches("<p>").count(), 128);
        assert_eq!(native.matches("<strong>").count(), 128);
        assert_eq!(native.matches("<a ").count(), 128);
    }

    #[test]
    fn unused_generic_style_wrapper_can_degrade_to_native_semantics() {
        let result = sanitize_mail_html(
            r#"<style>.unused { background:#fff; display:grid; width:900px }</style>
               <p>Automatic notice</p><a href="https://example.com">Contact</a>"#,
        );

        assert_eq!(result.structure, MailHtmlStructure::Native);
        let native = result.native_fragment.expect("native fragment");
        assert!(!native.contains("<style"));
        assert!(native.contains("href=\"https://example.com\""));
    }

    #[test]
    fn style_dependent_dom_stays_isolated() {
        let result = sanitize_mail_html(
            r#"<style>.card { background:#fff; display:grid; width:900px }</style>
               <div class="card"><a href="https://example.com">Designed card</a></div>"#,
        );

        assert_eq!(result.structure, MailHtmlStructure::Isolated);
        assert!(result.native_fragment.is_none());
    }

    #[test]
    fn layout_attributes_and_backgrounds_remain_isolated() {
        for source in [
            r#"<div style="width:640px">fixed</div>"#,
            r#"<div style="display:grid">grid</div>"#,
            r##"<section bgcolor="#fff">background</section>"##,
            r#"<table><tr><td>layout</td></tr></table>"#,
        ] {
            assert_eq!(
                sanitize_mail_html(source).structure,
                MailHtmlStructure::Isolated,
                "source should remain isolated: {source}",
            );
        }
    }

    #[test]
    fn sent_stationery_keeps_its_transport_line_rhythm_when_isolated() {
        let result = sanitize_mail_html(
            r#"<div data-mine-mail-stationery="lined" style="min-height:168px;padding:28px;background-image:repeating-linear-gradient(to bottom,transparent 0,transparent 27px,#dbe5ee 28px);line-height:28px;mso-line-height-rule:exactly;"><p style="margin:0;min-height:28px;line-height:28px;mso-line-height-rule:exactly;">第一行</p><p style="margin:0;min-height:28px;line-height:28px;mso-line-height-rule:exactly;">第二行</p></div>"#,
        );

        assert_eq!(result.structure, MailHtmlStructure::Isolated);
        assert!(result.fragment.contains("background-image:"));
        assert!(
            result
                .fragment
                .contains(r#"data-mine-mail-stationery="lined""#)
        );
        assert_eq!(result.fragment.matches("margin:0").count(), 2);
        assert_eq!(result.fragment.matches("line-height:28px").count(), 3);
        assert!(result.fragment.contains("mso-line-height-rule:exactly"));

        let invalid_marker = sanitize_mail_html(
            r#"<div data-mine-mail-stationery="unknown" style="background:#fff">正文</div>"#,
        );
        assert!(
            !invalid_marker
                .fragment
                .contains("data-mine-mail-stationery")
        );
    }

    #[test]
    fn short_or_plain_stationery_never_loses_its_paper_to_native_degradation() {
        for source in [
            r#"<div data-mine-mail-stationery="lined">默认草稿<br>第二行</div>"#,
            r#"<div data-mine-mail-stationery="grid"><strong>短正文</strong></div>"#,
        ] {
            let result = sanitize_mail_html(source);

            assert_eq!(result.structure, MailHtmlStructure::Isolated);
            assert!(result.native_fragment.is_none());
            assert!(result.fragment.contains("data-mine-mail-stationery="));
        }
    }

    #[test]
    fn bounded_images_are_native_but_large_image_galleries_are_isolated() {
        let bounded = sanitize_mail_html(
            r#"<p>Hello <a href="https://example.com">there</a></p>
               <img src="https://images.example/one.png" alt="one">"#,
        );
        assert_eq!(bounded.structure, MailHtmlStructure::Native);
        assert!(bounded.has_remote_images);

        let gallery = sanitize_mail_html(
            r#"<p>Gallery</p><img src="https://images.example/1.png"><img src="https://images.example/2.png"><img src="https://images.example/3.png"><img src="https://images.example/4.png">"#,
        );
        assert_eq!(gallery.structure, MailHtmlStructure::Isolated);
    }

    #[test]
    fn small_signature_table_degrades_to_the_native_reader() {
        let result = sanitize_mail_html(
            r#"<div id="mail" style="width:640px;color:#333">
               <table class="signature" width="640" border="0" style="border-collapse:collapse">
               <colgroup><col width="72"><col></colgroup><tbody><tr>
               <td style="width:72px;min-width:72px"><img alt="avatar" width="64" height="64" src="data:image/png;base64,AQID"></td>
               <td style="min-width:160px"><b>Myo</b><br><a href="https://paa.moe">myo@paa.moe</a></td>
               </tr></tbody></table><i>A short signature.</i></div>"#,
        );

        assert_eq!(result.structure, MailHtmlStructure::Native);
        let native = result.native_fragment.expect("native signature");
        assert!(native.contains("<table>"));
        assert!(native.contains("<td>"));
        assert!(native.contains("data:image/png;base64,AQID"));
        assert!(!native.contains("class="));
        assert!(!native.contains("style="));
        assert!(!native.contains("width="));
        assert!(!native.contains("border="));
    }

    #[test]
    fn compact_profile_card_with_ornamental_layout_uses_the_native_reader() {
        let result = sanitize_mail_html(
            r#"<div style="background:#fff;border-radius:12px;padding:18px">Short note</div>
               <table style="display:table;table-layout:fixed;width:100%;background:#fff">
                 <tbody><tr>
                   <td style="width:64px"><img alt="avatar" width="48" height="48"
                     src="data:image/png;base64,AQID"></td>
                   <td style="min-width:180px"><div style="font-weight:700">Example Person</div>
                     <a href="mailto:person@example.test">person@example.test</a></td>
                 </tr></tbody>
               </table>"#,
        );

        assert_eq!(result.structure, MailHtmlStructure::Native);
        let native = result.native_fragment.expect("native contact card");
        assert!(native.contains("Example Person"));
        assert!(native.contains("person@example.test"));
        assert!(native.contains("<table>"));
        assert!(!native.contains("style="));
        assert!(!native.contains("width="));
    }

    #[test]
    fn compact_text_notification_discards_ornamental_template_css() {
        let result = sanitize_mail_html(
            r#"<!doctype html><html><head>
               <style>.digest{background-color:#fff;color:#333}.user{display:flex;width:100%}</style>
               <style>.action{border-top:1px solid #ddd;padding-top:14px}</style>
               </head><body><div class="digest">
                 <table class="user"><tbody><tr>
                   <td><img alt="avatar" src="https://images.example/avatar.png"></td>
                   <td><strong>Example Member</strong><br><small>Active member · June 23</small></td>
                 </tr></tbody></table>
                 <p>This is a short conversational notification whose content is mostly text.</p><hr>
                 <p class="action"><a href="https://forum.example.test/topic/42">Open discussion</a>
                   or reply to this email to respond.</p>
                 <p>To stop these emails, <a href="https://forum.example.test/unsubscribe">unsubscribe here</a>.</p>
               </div></body></html>"#,
        );

        assert_eq!(result.structure, MailHtmlStructure::Native);
        let native = result.native_fragment.expect("native text notification");
        assert!(native.contains("mostly text"));
        assert!(native.contains("Open discussion"));
        assert!(!native.contains("<style"));
        assert!(!native.contains("class="));
        assert!(!native.contains("background-color"));
    }

    #[test]
    fn deeply_nested_presentation_notification_projects_to_native_semantics() {
        let source = wrap_in_presentation_tables(
            r#"<p><strong>Example Member</strong> left a comment.</p>
               <p>Short notification content with a
                 <a href="https://forum.example.test/thread/42">discussion link</a>.
               </p>
               <img alt=":one:" width="20" height="20" src="https://images.example/one.png">
               <img alt=":two:" width="20px" height="20px" src="https://images.example/two.png">
               <img alt="avatar" width="48" height="48" src="https://images.example/avatar.png">
               <p><small>Reply by email or open the discussion.</small></p>"#,
            8,
        );

        let result = sanitize_mail_html(&source);

        assert_eq!(result.structure, MailHtmlStructure::Native);
        assert!(result.has_remote_images);
        let native = result
            .native_fragment
            .expect("projected native notification");
        assert!(!native.contains("<table"));
        assert!(!native.contains("role="));
        assert!(!native.contains("width="));
        assert!(native.contains("<strong>Example Member</strong>"));
        assert!(native.contains("discussion link"));
        assert!(native.contains("href=\"https://forum.example.test/thread/42\""));
        assert_eq!(native.matches("<img").count(), 3);
        assert_eq!(
            native
                .matches("data-mine-mail-projected-small=\"true\"")
                .count(),
            3,
        );
        for expected in [
            "https://images.example/one.png",
            "https://images.example/two.png",
            "https://images.example/avatar.png",
        ] {
            assert!(native.contains(expected));
        }
    }

    #[test]
    fn presentation_projection_keeps_data_like_or_image_heavy_mail_isolated() {
        let three_columns = wrap_in_presentation_tables(
            r#"<table role="presentation"><tbody><tr>
                 <td><strong>Name</strong></td><td>Quantity</td><td>Price</td>
               </tr></tbody></table>"#,
            3,
        );
        let captioned = wrap_in_presentation_tables(
            r#"<table role="presentation"><caption>Quarterly totals</caption>
               <tbody><tr><td><strong>Revenue</strong></td><td>42</td></tr></tbody></table>"#,
            3,
        );
        let merged = wrap_in_presentation_tables(
            r#"<table role="presentation"><tbody><tr>
                 <td colspan="2"><strong>Combined result</strong></td>
               </tr></tbody></table>"#,
            3,
        );
        let image_heavy = wrap_in_presentation_tables(
            r#"<p><strong>Image digest</strong></p>
               <img alt="one" src="https://images.example/one.png">
               <img alt="two" src="https://images.example/two.png">
               <img alt="three" src="https://images.example/three.png">"#,
            3,
        );
        let oversized = wrap_in_presentation_tables(
            &format!(
                r#"<div class="{}"><strong>Oversized wrapper</strong></div>"#,
                "x".repeat(40 * 1024),
            ),
            3,
        );
        let excessively_deep = wrap_in_presentation_tables(
            r#"<p><strong>Excessively deep wrapper tree</strong></p>"#,
            49,
        );

        for source in [
            three_columns,
            captioned,
            merged,
            image_heavy,
            oversized,
            excessively_deep,
        ] {
            let result = sanitize_mail_html(&source);
            assert_eq!(
                result.structure,
                MailHtmlStructure::Isolated,
                "data-like or image-heavy presentation tables must retain isolation: {source}",
            );
            assert!(result.native_fragment.is_none());
        }
    }

    #[test]
    fn shallow_presentation_tables_do_not_enter_the_projection_path() {
        let source = wrap_in_presentation_tables(
            r#"<p><strong>Two shallow wrappers</strong></p>
               <a href="https://example.test">Open</a>"#,
            2,
        );

        let result = sanitize_mail_html(&source);

        assert_eq!(result.structure, MailHtmlStructure::Isolated);
        assert!(result.native_fragment.is_none());
    }

    #[test]
    fn marketing_and_layout_dependent_tables_stay_isolated() {
        for source in [
            r#"<table><tr><td><strong>One</strong><table><tr><td>Nested</td></tr></table></td></tr></table>"#,
            r#"<table><tr><td><strong>1</strong></td></tr><tr><td>2</td></tr><tr><td>3</td></tr><tr><td>4</td></tr><tr><td>5</td></tr></table>"#,
            r##"<table bgcolor="#fff"><tr><td><strong>Card</strong></td></tr></table>"##,
            r#"<style>.signature{display:grid}</style><table class="signature"><tr><td><strong>Styled</strong></td></tr></table>"#,
        ] {
            assert_eq!(
                sanitize_mail_html(source).structure,
                MailHtmlStructure::Isolated,
                "table should remain isolated: {source}",
            );
        }
    }

    #[test]
    fn xhtml_document_titles_never_become_visible_body_copy() {
        let result = sanitize_mail_html(
            r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN"
               "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">
               <html xmlns="http://www.w3.org/1999/xhtml"><head>
               <meta charset="utf-8"><title>Repeated subject</title>
               <style>.mail { color: #123; }</style>
               </head><body><table><tr><td>Actual body</td></tr></table></body></html>"#,
        );

        assert!(!result.fragment.contains("Repeated subject"));
        assert!(result.fragment.contains("Actual body"));
        assert_eq!(result.structure, MailHtmlStructure::Isolated);
    }

    #[test]
    fn netease_plain_reply_becomes_a_nested_collapsible_history() {
        let text = "Thanks for the thoughtful reply.\n\nAll the best.\n\n---- 回复的原邮件 ----\n| 发件人 | sender@example.com |\n| 日期 | 2026-07-01 |\n| 收件人 | receiver@example.com |\n| 主题 | Earlier note |\nOriginal message body.\n\n---- 回复的原邮件 ----\n| 发件人 | receiver@example.com |\nOlder nested quote.";

        let segments = segment_mail_body(Some(text), None, false);

        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert_eq!(segments[0].quote_depth, 0);
        assert!(segments[0].content.starts_with("Thanks for"));
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert_eq!(segments[1].quote_depth, 1);
        assert_eq!(segments[1].confidence, MailBodySegmentConfidence::High);
        assert_eq!(segments[1].content, "Original message body.");
        let first_metadata = segments[1]
            .quote_metadata
            .as_ref()
            .expect("first quoted message metadata");
        assert_eq!(first_metadata.subject.as_deref(), Some("Earlier note"));
        assert_eq!(first_metadata.sender.as_deref(), Some("sender@example.com"));
        assert_eq!(
            first_metadata.recipient.as_deref(),
            Some("receiver@example.com")
        );
        assert_eq!(first_metadata.sent_at.as_deref(), Some("2026-07-01"));
        assert!(!segments[1].content.starts_with('|'));
        assert!(!segments[1].content.contains("回复的原邮件"));
        assert_eq!(segments[2].kind, MailBodySegmentKind::Quoted);
        assert_eq!(segments[2].quote_depth, 2);
        assert_eq!(segments[2].content, "Older nested quote.");
        assert_eq!(
            segments[2]
                .quote_metadata
                .as_ref()
                .and_then(|metadata| metadata.sender.as_deref()),
            Some("receiver@example.com")
        );
        assert!(!segments[2].content.starts_with('|'));
    }

    #[test]
    fn mine_mail_plain_forward_keeps_a_metadata_card_when_the_body_is_empty() {
        let text = "Forwarding this for reference.\n\n---------- Forwarded message ----------\nSubject: Original subject\nFrom: \"Original Sender\" <sender@example.com>\nDate: 2026-07-31T04:06:14Z\nTo: <receiver@example.com>\nCc: copy@example.com\n";

        let segments = segment_mail_body(Some(text), None, false);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert_eq!(segments[0].content, "Forwarding this for reference.");
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert!(segments[1].content.is_empty());
        let metadata = segments[1]
            .quote_metadata
            .as_ref()
            .expect("forward metadata");
        assert_eq!(metadata.subject.as_deref(), Some("Original subject"));
        assert_eq!(
            metadata.sender.as_deref(),
            Some("\"Original Sender\" <sender@example.com>")
        );
        assert_eq!(
            metadata.recipient.as_deref(),
            Some("<receiver@example.com>")
        );
        assert_eq!(metadata.sent_at.as_deref(), Some("2026-07-31T04:06:14Z"));
    }

    #[test]
    fn mine_mail_multipart_forward_keeps_a_metadata_card_when_the_body_is_empty() {
        let text = "Forwarding this for reference.\n\n---------- Forwarded message ----------\nSubject: Original subject\nFrom: \"Original Sender\" <sender@example.com>\nDate: 2026-07-31T04:06:14Z\nTo: <receiver@example.com>\n";
        let html = r#"<div class="mine-mail-authored"><p>Forwarding this for reference.</p></div><br>
            <div class="mine-mail-forward">
              <div>---------- Forwarded message ----------</div>
              <div><strong>Subject:</strong> Original subject</div>
              <div><strong>From:</strong> &quot;Original Sender&quot; &lt;sender@example.com&gt;</div>
              <div><strong>Date:</strong> 2026-07-31T04:06:14Z</div>
              <div><strong>To:</strong> &lt;receiver@example.com&gt;</div><br>
              <blockquote type="cite"></blockquote>
            </div>"#;

        let segments = segment_mail_body(Some(text), Some(html), false);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert!(segments[1].content.is_empty());
        assert!(!segments[1].is_html);
        let metadata = segments[1]
            .quote_metadata
            .as_ref()
            .expect("metadata-only forward card");
        assert_eq!(metadata.subject.as_deref(), Some("Original subject"));
        assert_eq!(
            metadata.sender.as_deref(),
            Some("\"Original Sender\" <sender@example.com>")
        );
        assert_eq!(
            metadata.recipient.as_deref(),
            Some("<receiver@example.com>")
        );
        assert_eq!(metadata.sent_at.as_deref(), Some("2026-07-31T04:06:14Z"));
        assert_eq!(segments[1].confidence, MailBodySegmentConfidence::High);
    }

    #[test]
    fn mine_mail_html_forward_extracts_metadata_and_keeps_only_the_quoted_body() {
        let text = "Forwarding this for reference.\n\n---------- Forwarded message ----------\nSubject: Original subject\nFrom: \"Original Sender\" <sender@example.com>\nDate: 2026-07-31T04:06:14Z\nTo: <receiver@example.com>\n\nOriginal rich body.";
        let html = r#"<div class="mine-mail-authored"><p>Forwarding this for reference.</p></div><br>
            <div class="mine-mail-forward">
              <div>---------- Forwarded message ----------</div>
              <div><strong>Subject:</strong> Original subject</div>
              <div><strong>From:</strong> &quot;Original Sender&quot; &lt;sender@example.com&gt;</div>
              <div><strong>Date:</strong> 2026-07-31T04:06:14Z</div>
              <div><strong>To:</strong> &lt;receiver@example.com&gt;</div><br>
              <blockquote type="cite"><p>Original <strong>rich</strong> body.</p></blockquote>
            </div>"#;

        let segments = segment_mail_body(Some(text), Some(html), false);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert!(
            segments[0]
                .content
                .contains("Forwarding this for reference.")
        );
        assert!(!segments[0].content.contains("Forwarded message"));
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert!(segments[1].is_html);
        assert!(segments[1].content.contains("Original"));
        assert!(segments[1].content.contains("<strong>rich</strong>"));
        assert!(!segments[1].content.contains("Subject:"));
        let metadata = segments[1]
            .quote_metadata
            .as_ref()
            .expect("forward metadata");
        assert_eq!(metadata.subject.as_deref(), Some("Original subject"));
        assert_eq!(
            metadata.sender.as_deref(),
            Some("\"Original Sender\" <sender@example.com>")
        );
        assert_eq!(
            metadata.recipient.as_deref(),
            Some("<receiver@example.com>")
        );
        assert_eq!(metadata.sent_at.as_deref(), Some("2026-07-31T04:06:14Z"));
        assert_eq!(segments[1].confidence, MailBodySegmentConfidence::High);
    }

    #[test]
    fn legacy_mine_mail_separator_is_folded_without_matching_ordinary_prose() {
        let legacy = "这是回复内容\n\n—— 原邮件 ——\n原来的正文";
        let prose = "这是回复内容\n\n我正在讨论原邮件，但这仍然属于正文。";

        let segments = segment_mail_body(Some(legacy), None, false);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert_eq!(segments[0].content, "这是回复内容");
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert_eq!(segments[1].content, "原来的正文");
        assert!(segment_mail_body(Some(prose), None, false).is_empty());
    }

    #[test]
    fn mine_mail_at_wrote_reply_strips_the_plain_quote_prefix() {
        let text = "New reply\n\nAt 2026-07-17 09:54:29 +08:00, \"Sender\" <sender@example.com> wrote:\n> Original body\n> Second line";

        let segments = segment_mail_body(Some(text), None, true);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].content, "New reply");
        assert_eq!(segments[1].content, "Original body\nSecond line");
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert_eq!(
            segments[1]
                .quote_metadata
                .as_ref()
                .and_then(|metadata| metadata.sender.as_deref()),
            Some("\"Sender\" <sender@example.com>")
        );
    }

    #[test]
    fn mine_mail_nested_at_wrote_history_becomes_sibling_cards() {
        let text = "Newest reply\n\nAt 2026-07-17 09:54:29 +08:00, \"Sender\" <sender@example.com> wrote:\n> Parent reply\n>\n> At 2026-07-16 08:30:00 +08:00, \"Older\" <older@example.com> wrote:\n> > Oldest body";

        let segments = segment_mail_body(Some(text), None, true);

        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].content, "Newest reply");
        assert_eq!(segments[1].content, "Parent reply");
        assert_eq!(segments[1].quote_depth, 1);
        assert_eq!(segments[2].content, "Oldest body");
        assert_eq!(segments[2].quote_depth, 2);
        assert_eq!(
            segments[2]
                .quote_metadata
                .as_ref()
                .and_then(|metadata| metadata.sender.as_deref()),
            Some("\"Older\" <older@example.com>")
        );
    }

    #[test]
    fn nested_at_wrote_history_merges_cached_metadata_by_quote_depth() {
        let text = "Newest reply\n\nAt 2026-07-20 01:46:26 +00:00, <parent@example.com> wrote:\n> Parent reply\n>\n> At 2026-07-20 01:45:53 +00:00, <root@example.com> wrote:\n> > Oldest body";
        let metadata_chain = vec![
            Some(MailBodySegmentMetadata {
                subject: Some("Re: test1".to_owned()),
                sender: Some("parent@example.com".to_owned()),
                recipient: Some("root@example.com".to_owned()),
                sent_at: Some("2026-07-20T01:46:26Z".to_owned()),
            }),
            Some(MailBodySegmentMetadata {
                subject: Some("test1".to_owned()),
                sender: Some("root@example.com".to_owned()),
                recipient: Some("parent@example.com".to_owned()),
                sent_at: Some("2026-07-20T01:45:53Z".to_owned()),
            }),
        ];

        let segments =
            segment_mail_body_with_metadata_chain(Some(text), None, true, &metadata_chain);

        assert_eq!(segments.len(), 3);
        let direct = segments[1]
            .quote_metadata
            .as_ref()
            .expect("direct parent metadata");
        assert_eq!(direct.subject.as_deref(), Some("Re: test1"));
        assert_eq!(direct.recipient.as_deref(), Some("root@example.com"));
        let root = segments[2].quote_metadata.as_ref().expect("root metadata");
        assert_eq!(root.subject.as_deref(), Some("test1"));
        assert_eq!(root.sender.as_deref(), Some("<root@example.com>"));
        assert_eq!(root.recipient.as_deref(), Some("parent@example.com"));
        assert_eq!(root.sent_at.as_deref(), Some("2026-07-20 01:45:53 +00:00"));
    }

    #[test]
    fn cached_metadata_is_not_applied_when_the_detected_sender_disagrees() {
        let text = "Newest reply\n\nAt 2026-07-20 01:46:26 +00:00, <parent@example.com> wrote:\n> Parent reply\n>\n> At 2026-07-20 01:45:53 +00:00, <root@example.com> wrote:\n> > Oldest body";
        let metadata_chain = vec![
            None,
            Some(MailBodySegmentMetadata {
                subject: Some("Unrelated subject".to_owned()),
                sender: Some("someone-else@example.com".to_owned()),
                recipient: Some("unrelated@example.com".to_owned()),
                sent_at: Some("2026-07-19T00:00:00Z".to_owned()),
            }),
        ];

        let segments =
            segment_mail_body_with_metadata_chain(Some(text), None, true, &metadata_chain);
        let root = segments[2]
            .quote_metadata
            .as_ref()
            .expect("detected root metadata");

        assert!(root.subject.is_none());
        assert_eq!(root.sender.as_deref(), Some("<root@example.com>"));
        assert!(root.recipient.is_none());
        assert_eq!(root.sent_at.as_deref(), Some("2026-07-20 01:45:53 +00:00"));
    }

    #[test]
    fn netease_at_wrote_reply_keeps_rich_original_content_with_parent_metadata() {
        let text = "\n\n123\n\n\nAt 2026-07-17 09:54:29, \"tantless\" <sender@example.com> wrote:\n\n1\nEarlier reply";
        let html = r#"<div style="background:#aaa"><div style="font-size:14px">123</div></div>
            <p>At 2026-07-17 09:54:29, &quot;tantless&quot; &lt;sender@example.com&gt; wrote:</p>
            <blockquote id="isReplyContent" style="margin:0"><div>1</div><div>Earlier <a href="https://paa.moe">linked reply</a></div><img alt="avatar" src="data:image/png;base64,AQID"></blockquote>"#;
        let parent = MailBodySegmentMetadata {
            subject: Some("1".to_owned()),
            sender: Some("tantless <sender@example.com>".to_owned()),
            recipient: Some("Mine Mail <receiver@example.com>".to_owned()),
            sent_at: Some("2026-07-17T09:54:29+08:00".to_owned()),
        };

        let segments = segment_mail_body_with_metadata(Some(text), Some(html), true, Some(&parent));

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert_eq!(segments[0].content, "123");
        assert!(!segments[0].is_html);
        assert_eq!(segments[0].structure, MailHtmlStructure::PlainEquivalent);
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert!(segments[1].is_html);
        assert!(!segments[1].content.contains("At 2026"));
        assert!(segments[1].content.contains("href=\"https://paa.moe\""));
        assert!(segments[1].content.contains("data:image/png;base64,AQID"));
        assert_eq!(segments[1].quote_metadata.as_ref(), Some(&parent));
    }

    #[test]
    fn netease_html_only_reply_removes_at_wrote_intro_from_authored_content() {
        let html = r#"<div style="font-size:14px">Short reply</div>
            <p>At 2026-07-17 09:54:29, &quot;tantless&quot; &lt;sender@example.com&gt; wrote:</p>
            <blockquote id="isReplyContent" style="margin:0"><div>Original body</div></blockquote>"#;
        let parent = MailBodySegmentMetadata {
            subject: Some("Original subject".to_owned()),
            sender: Some("sender@example.com".to_owned()),
            recipient: Some("receiver@example.com".to_owned()),
            sent_at: Some("2026-07-17T09:54:29+08:00".to_owned()),
        };

        let segments = segment_mail_body_with_metadata(None, Some(html), true, Some(&parent));

        assert_eq!(segments.len(), 2);
        assert!(!segments[0].content.contains("At 2026"));
        assert_eq!(segments[1].quote_metadata.as_ref(), Some(&parent));
        assert_eq!(segments[1].confidence, MailBodySegmentConfidence::High);
    }

    #[test]
    fn long_netease_history_is_split_without_an_arbitrary_depth_limit() {
        let mut text = String::from("Newest authored reply.");
        for index in 1..=16 {
            text.push_str(&format!(
                "\n\n---- 回复的原邮件 ----\n| 发件人 | sender{index}@example.com |\nQuoted message {index}."
            ));
        }

        let segments = segment_mail_body(Some(&text), None, false);

        assert_eq!(segments.len(), 17);
        assert_eq!(segments[16].kind, MailBodySegmentKind::Quoted);
        assert_eq!(segments[16].quote_depth, 16);
        assert_eq!(segments[16].content, "Quoted message 16.");
    }

    #[test]
    fn prefixed_plain_quotes_keep_inline_authored_replies_in_order() {
        let text = "My opening reply.\n\nOn Monday, Alex wrote:\n> First question?\n\nMy inline answer.\n\n> Second question?";

        let segments = segment_mail_body(Some(text), None, true);

        assert_eq!(segments.len(), 4);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert_eq!(segments[2].kind, MailBodySegmentKind::Authored);
        assert_eq!(segments[3].kind, MailBodySegmentKind::Quoted);
        assert!(segments[1].content.contains("First question?"));
        assert!(!segments[1].content.contains("> First"));
    }

    #[test]
    fn gmail_html_only_reply_uses_dom_quote_boundary() {
        let html = r#"<div>My short reply.</div>
            <div class="gmail_quote"><div>On Monday, Alex wrote:</div>
            <blockquote><p>Original <strong>message</strong>.</p></blockquote></div>"#;

        let segments = segment_mail_body(None, Some(html), true);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, MailBodySegmentKind::Authored);
        assert!(segments[0].is_html);
        assert!(segments[0].content.contains("My short reply"));
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert!(segments[1].content.contains("Original"));
        assert_eq!(segments[1].confidence, MailBodySegmentConfidence::High);
    }

    #[test]
    fn outlook_html_only_reply_treats_the_reply_header_as_a_suffix_boundary() {
        let html = r#"<html><body><div>My Outlook reply.</div><hr>
            <div id="divRplyFwdMsg"><b>From:</b> sender@example.com<br>
            <b>To:</b> receiver@example.com<br><b>Subject:</b> Earlier note</div>
            <div>Original Outlook body.</div></body></html>"#;

        let segments = segment_mail_body(None, Some(html), true);

        assert_eq!(segments.len(), 2);
        assert!(segments[0].content.contains("My Outlook reply"));
        assert_eq!(segments[1].kind, MailBodySegmentKind::Quoted);
        assert!(segments[1].content.contains("Original Outlook body"));
        assert_eq!(segments[1].confidence, MailBodySegmentConfidence::High);
    }

    #[test]
    fn generic_blockquote_uses_medium_confidence_only_for_a_known_reply() {
        let html = r#"<p>My reply.</p><blockquote type="cite"><p>Earlier body.</p></blockquote>"#;

        let reply_segments = segment_mail_body(None, Some(html), true);
        let standalone_segments = segment_mail_body(None, Some(html), false);

        assert_eq!(reply_segments.len(), 2);
        assert_eq!(
            reply_segments[1].confidence,
            MailBodySegmentConfidence::Medium
        );
        assert!(standalone_segments.is_empty());
    }

    #[test]
    fn ordinary_html_is_not_split_without_quote_evidence() {
        let segments = segment_mail_body(
            Some("A greater-than sign is ordinary prose: 2 > 1."),
            Some("<p>A greater-than sign is ordinary prose: 2 &gt; 1.</p>"),
            false,
        );

        assert!(segments.is_empty());
    }
}
