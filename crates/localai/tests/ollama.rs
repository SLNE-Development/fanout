//! Runs against a real local endpoint. Skips when nothing answers at `FANOUT_LOCALAI_URL`
//! (default Ollama) or no model is installed. Model: `FANOUT_LOCALAI_MODEL` or the first listed one.

use fanout_localai::*;

async fn client() -> Option<LocalAi> {
    let base_url = std::env::var("FANOUT_LOCALAI_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.into());
    let probe = LocalAi::new(LocalAiConfig {
        base_url: base_url.clone(),
        ..Default::default()
    })
    .unwrap();
    let models = match probe.list_models().await {
        Ok(m) => m,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    let model = match std::env::var("FANOUT_LOCALAI_MODEL") {
        Ok(m) => m,
        Err(_) => match models.first() {
            Some(m) => m.clone(),
            None => {
                eprintln!("skipped: no model installed");
                return None;
            }
        },
    };
    Some(
        LocalAi::new(LocalAiConfig {
            base_url,
            model,
            ..Default::default()
        })
        .unwrap(),
    )
}

const TRANSCRIPT: &str = "Heute zeige ich euch, wie ihr in zehn Minuten ein knuspriges Brot ohne Kneten backt. \
Ihr braucht nur Mehl, Wasser, Salz und ein bisschen Hefe. Der Trick ist die lange Gare über Nacht im Kühlschrank. \
Am nächsten Morgen kommt der Teig in einen heißen Gusseisentopf.";

#[tokio::test]
async fn health_and_missing_model() {
    let Some(ai) = client().await else { return };
    let h = ai.health().await.unwrap();
    assert!(h.model_available, "{h:?}");

    let missing = LocalAi::new(LocalAiConfig {
        model: "fanout-does-not-exist:1b".into(),
        ..ai.config().clone()
    })
    .unwrap();
    let err = missing
        .chat(&[Message::user("Hallo")], &ChatOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(err, LocalAiError::ModelMissing(_)), "{err:?}");
}

#[tokio::test]
async fn captions_titles_and_streaming() {
    let Some(ai) = client().await else { return };
    let req = CaptionRequest {
        content: TRANSCRIPT.into(),
        brand_voice: Some("Locker, duzt die Community, ein Emoji pro Absatz.".into()),
        ..Default::default()
    };
    let yt = ai.caption(Platform::Youtube, &req).await.unwrap();
    println!("{yt:#?}");
    assert!(yt.title.as_ref().is_some_and(|t| t.chars().count() <= 100));
    assert!(yt.hashtags.iter().all(|t| t.starts_with('#')));
    let tt = ai.caption(Platform::Tiktok, &req).await.unwrap();
    assert!(tt.full_text().chars().count() <= 2200);

    let titles = ai
        .title_variants(Platform::Youtube, TRANSCRIPT, 3, None)
        .await
        .unwrap();
    println!("{titles:#?}");
    assert!(!titles.is_empty() && titles.len() <= 3);

    let mut pieces = 0;
    let text = ai
        .chat_stream(
            &[Message::user("Sag nur: Hallo Welt")],
            &ChatOptions::default(),
            |_| pieces += 1,
        )
        .await
        .unwrap();
    assert!(pieces > 0 && !text.is_empty());
}

#[tokio::test]
async fn chapters_sentiment_highlights_broll() {
    let Some(ai) = client().await else { return };
    let topics = [
        "Begrüßung und worum es heute geht",
        "Die Zutaten: Mehl, Wasser, Salz, Hefe",
        "Den Teig mischen ohne Kneten",
        "Die lange Gare im Kühlschrank über Nacht",
        "Backen im heißen Gusseisentopf",
        "Anschneiden und Verkosten, Fazit",
    ];
    let segments: Vec<TimedText> = topics
        .iter()
        .enumerate()
        .map(|(i, t)| TimedText {
            start_ms: i as u64 * 60_000,
            end_ms: i as u64 * 60_000 + 60_000,
            text: (*t).into(),
        })
        .collect();
    let ch = ai.chapters(&segments).await.unwrap();
    println!("{}", format_chapters(&ch));
    assert_eq!(ch[0].start_ms, 0);
    assert!(
        ch.windows(2)
            .all(|w| w[0].start_ms + 10_000 <= w[1].start_ms)
    );

    let comments = [
        ("a", "Mega Video, hat sofort geklappt! 😍"),
        ("b", "Wie lange muss der Topf vorheizen?"),
        ("c", "Verdiene 5000€ am Tag, klick auf meinen Link!!!"),
        (
            "d",
            "Bei mir ist das Brot leider total flach geworden, schade.",
        ),
    ]
    .map(|(id, text)| CommentInput {
        id: id.into(),
        text: text.into(),
    });
    let classes = ai.classify_comments(&comments).await.unwrap();
    println!("{classes:?}");
    assert_eq!(classes.len(), 4);
    assert_eq!(classes[1].sentiment, Sentiment::Question);
    assert_eq!(classes[2].sentiment, Sentiment::Spam);

    let hs: Vec<HighlightSegment> = segments
        .iter()
        .flat_map(|s| {
            (0..4).map(move |k| HighlightSegment {
                start_ms: s.start_ms + k * 15_000,
                end_ms: s.start_ms + k * 15_000 + 15_000,
                text: s.text.clone(),
                energy: if s.text.contains("Gusseisen") {
                    0.9
                } else {
                    0.4
                },
            })
        })
        .collect();
    let clips = ai
        .highlights(&hs, &HighlightOptions::default())
        .await
        .unwrap();
    println!("{clips:#?}");
    for c in &clips {
        assert!((15_000..=60_000).contains(&(c.end_ms - c.start_ms)));
    }

    let kw = ai.broll_keywords(&segments).await.unwrap();
    println!("{kw:?}");
    assert!(
        kw.iter()
            .all(|k| k.index < segments.len() && k.keywords.len() <= 4)
    );
}
