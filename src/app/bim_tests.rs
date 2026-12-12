//! Comandi BIM dall'app (spec §3, §4.2, §5.1 e §5.2): `AL_DEMOLISCI`,
//! `AL_NUOVO`, la scelta dell'unità `AL_UNITA`, `AL_STATO`, `AL_LOCALE`,
//! `AL_AGGIORNA` e, dalla parte 2, `AL_ALTEZZA`, `AL_ABACO` e `AL_ABACO_CSV`,
//! guidati come da uno script o dalla riga di comando. Coprono
//! ciò che i test di `bim::commands` non vedono: l'unità letta dal disegno, i
//! layer creati in un passo di annullamento a sé, l'istantanea della geometria
//! e il rilievo che resta intatto.
//!
//! Negli script lo spessore si scrive col punto («0.12»): la virgola farebbe
//! leggere al runner le coordinate (0;12). Il numero di un locale vuoto è
//! l'Invio con cui il runner chiude la riga: `AL_LOCALE 2,1.5 A` dà il punto,
//! il nome e il numero vuoto.
//!
//! `AL_ESTRAI` e `AL_ABACO_CSV` scrivono in cartelle nuove sotto la cartella
//! temporanea, tolte a fine test: mai file o impostazioni dell'utente.

use super::{Message, ModalKind, OpenCADStudio};
use crate::bim::abaco::TableKind;
use crate::bim::aperture::{apertures_in, missing_layer as aperture_layer_missing, ApertureKind, ApertureState};
use crate::bim::abaco_table::tables_in;
use crate::bim::extract::{file_name, Elaborato};
use crate::bim::fixtures::{case_a, case_a_with_door, move_to_layer, shift_tramezzo, Form, LAYER_MURI};
use crate::bim::record;
use crate::bim::report::Notice;
use crate::bim::rooms::{rooms_in, Phase, Room, RoomPart};
use crate::bim::units::DrawingUnit;
use crate::bim::zone::{missing_layers, read_zone, zones_in, Zone, ZoneState};
use crate::bim::{
    ACI_GIALLO, ACI_ROSSO, APP_ABACO, APP_APERTURA, APP_LOCALE, APP_ZONA, LAYER_ABACO, LAYER_APERTURE,
    LAYER_DEMOLIZIONI,
    LAYER_LOCALI, LAYER_LOCALI_PROGETTO, LAYER_NUOVE,
};
use crate::command::StepInput;
use crate::ui::window::bim_extract::{BimMsg, OVERWRITE_BUTTON, OVERWRITE_NOTE};
use document::entities::table::Table;
use document::entities::{Arc, Line, LwPolyline, MText};
use document::objects::{ObjectType, TableStyle};
use document::xdata::{ExtendedDataRecord, XDataValue};
use document::{Document, Color, EntityType, Handle, Vector3};
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn fresh_app() -> OpenCADStudio {
    let mut app = OpenCADStudio::new_for_test();
    app.automation_op(r#"{"op":"new"}"#);
    app
}

/// Le entità nello spazio modello del tab attivo, con `INSUNITS` = `insunits`.
fn load(app: &mut OpenCADStudio, entities: Vec<EntityType>, insunits: i16) {
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.insertion_units = insunits;
    for entity in entities {
        app.tabs[i].scene.add_entity(entity);
    }
}

/// Una riga intera, come da script: il comando, i suoi argomenti, poi Invio.
/// La riga va nel JSON con le sue sequenze di escape (i percorsi di Windows
/// hanno le barre rovesciate).
fn run(app: &mut OpenCADStudio, cmd: &str) {
    app.automation_op(&serde_json::json!({ "op": "run", "cmd": cmd }).to_string());
    let i = app.active_tab;
    app.finish_pending_history(i);
}

/// Una risposta al comando in corso, senza Invio finale.
fn answer(app: &mut OpenCADStudio, text: &str) {
    let task = app.feed_active_cmd(text);
    app.drive_headless_task(task).expect("nessun dialogo");
}

fn undo(app: &mut OpenCADStudio) {
    let _ = app.update(Message::History(crate::ui::messages::HistoryMsg::Undo));
}

fn doc(app: &OpenCADStudio) -> &Document {
    &app.tabs[app.active_tab].scene.session.document
}

fn history(app: &OpenCADStudio) -> String {
    app.command_line.history_plain_text()
}

fn active_command(app: &OpenCADStudio) -> Option<&'static str> {
    app.tabs[app.active_tab]
        .active_cmd
        .as_ref()
        .map(|c| c.name())
}

fn undo_steps(app: &OpenCADStudio) -> usize {
    app.tabs[app.active_tab].history.undo_stack.len()
}

/// Le entità del rilievo (layer `MURI`) per intero: `EntityType` confronta
/// handle, layer, colore, tipo e spessore di linea, geometria e il resto.
fn rilievo_snapshot(app: &OpenCADStudio) -> Vec<(Handle, EntityType)> {
    let mut entities: Vec<(Handle, EntityType)> = doc(app)
        .entities()
        .filter(|entity| entity.common().layer == LAYER_MURI)
        .map(|entity| (entity.common().handle, entity.clone()))
        .collect();
    entities.sort_by_key(|(handle, _)| handle.value());
    entities
}

fn layer_color(app: &OpenCADStudio, name: &str) -> Option<Color> {
    doc(app).layers.get(name).map(|layer| layer.color.clone())
}

#[test]
fn demolish_tramezzo_from_command_line() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let before = rilievo_snapshot(&app);
    assert_eq!(before.len(), 12, "il caso A a linee continue ha 12 LINE");

    run(&mut app, "AL_DEMOLISCI 4.05,0 4.05,3 N");

    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {}", history(&app));
    assert_eq!(zones[0].zone.state, ZoneState::Demolito);
    assert!(!zones[0].zone.varco);
    assert!((zones[0].zone.thickness.unwrap() - 0.10).abs() < 1e-9);
    let hatch = doc(&app).get_entity(zones[0].handle).unwrap();
    assert_eq!(hatch.common().layer, LAYER_DEMOLIZIONI);
    assert_eq!(hatch.common().color, Color::from_index(ACI_GIALLO));
    assert_eq!(rilievo_snapshot(&app), before, "il rilievo non si tocca");
    assert_eq!(doc(&app).header.insertion_units, 6);
    assert_eq!(active_command(&app), None);

    // Un solo annullamento rimuove la zona; i layer sono un passo a sé.
    undo(&mut app);
    assert!(zones_in(doc(&app)).is_empty());
    assert!(
        !missing_layers(doc(&app)),
        "i layer restano dopo il primo annullamento"
    );
    undo(&mut app);
    assert!(
        missing_layers(doc(&app)),
        "il secondo annullamento toglie i layer"
    );
    assert_eq!(rilievo_snapshot(&app), before);
}

#[test]
fn unit_is_asked_and_insunits_untouched() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Centimetri), 0);

    run(&mut app, "AL_DEMOLISCI");
    assert_eq!(active_command(&app), Some("AL_UNITA"));
    assert!(
        history(&app).contains(
            "Unità del disegno non specificata (INSUNITS = 0). [Millimetri/Centimetri/Metri]:"
        ),
        "storia: {}",
        history(&app)
    );
    assert_eq!(record::read(doc(&app)).unit, None);
    assert!(
        missing_layers(doc(&app)),
        "nessun layer prima di sapere l'unità"
    );

    answer(&mut app, "CM");
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Centimetri));
    assert_eq!(
        doc(&app).header.insertion_units,
        0,
        "INSUNITS non si scrive mai"
    );
    assert_eq!(
        active_command(&app),
        Some("AL_DEMOLISCI"),
        "AL_DEMOLISCI riparte"
    );
    assert_eq!(app.bim_pending, None);

    // La zona si misura in centimetri: il tramezzo è spesso 10.
    for token in ["405,0", "405,300", "N"] {
        answer(&mut app, token);
    }
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {}", history(&app));
    assert!((zones[0].zone.thickness.unwrap() - 10.0).abs() < 1e-6);
    assert_eq!(doc(&app).header.insertion_units, 0);

    // Zona, layer e unità: tre passi di annullamento.
    undo(&mut app);
    undo(&mut app);
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Centimetri));
    undo(&mut app);
    assert_eq!(
        record::read(doc(&app)).unit,
        None,
        "AL_UNITA è un passo di annullamento"
    );
    assert_eq!(doc(&app).header.insertion_units, 0);
}

/// Uno script risponde all'unità nella stessa riga, e il comando prosegue.
#[test]
fn script_answers_the_unit_inline() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Millimetri), 0);

    run(&mut app, "AL_DEMOLISCI MM 4050,0 4050,3000 N");

    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {}", history(&app));
    assert!((zones[0].zone.thickness.unwrap() - 100.0).abs() < 1e-6);
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Millimetri));
    assert_eq!(doc(&app).header.insertion_units, 0);
}

#[test]
fn known_unit_from_the_record_is_not_asked_again() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Centimetri), 0);
    run(&mut app, "AL_DEMOLISCI");
    answer(&mut app, "CM");
    let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));

    run(&mut app, "AL_NUOVO");
    assert_eq!(active_command(&app), Some("AL_NUOVO"));
}

/// Fix finale, punto 2: un disegno senza dizionario radice non può tenere il
/// record. `AL_UNITA` lo dice e non lascia un passo di annullamento vuoto né
/// segna il disegno come modificato.
#[test]
fn unit_record_that_cannot_be_written_leaves_no_undo_step() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 0);
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.named_objects_dict_handle = Handle::NULL;
    app.tabs[i].dirty = false;
    let steps = undo_steps(&app);

    run(&mut app, "AL_UNITA M");

    assert!(
        history(&app).contains("AL_UNITA: impossibile salvare l'unità nel disegno."),
        "storia: {}",
        history(&app)
    );
    assert_eq!(record::read(doc(&app)).unit, None);
    assert_eq!(undo_steps(&app), steps, "nessun passo vuoto");
    assert!(!app.tabs[i].dirty, "il disegno non è cambiato");
}

#[test]
fn inches_are_refused() {
    for command in ["AL_DEMOLISCI 4.05,0 4.05,3 N", "AL_NUOVO 2,0 2,3 0.12"] {
        let mut app = fresh_app();
        load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 1);
        let before = rilievo_snapshot(&app);

        run(&mut app, command);

        assert!(
            history(&app).contains(
                "Unità del disegno non supportata (INSUNITS = 1): usa millimetri, centimetri o metri."
            ),
            "{command}: {}",
            history(&app)
        );
        assert!(zones_in(doc(&app)).is_empty(), "{command}: nessuna zona");
        assert!(missing_layers(doc(&app)), "{command}: nessun layer");
        assert_eq!(record::read(doc(&app)).unit, None);
        assert_eq!(doc(&app).header.insertion_units, 1);
        assert_eq!(active_command(&app), None);
        assert_eq!(rilievo_snapshot(&app), before);
    }
}

#[test]
fn layers_created_once_with_colors() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);

    run(&mut app, "AL_NUOVO 2,0 2,3 0.12");
    assert_eq!(
        layer_color(&app, LAYER_DEMOLIZIONI),
        Some(Color::from_index(ACI_GIALLO))
    );
    assert_eq!(
        layer_color(&app, LAYER_NUOVE),
        Some(Color::from_index(ACI_ROSSO))
    );
    assert!(layer_color(&app, LAYER_LOCALI).is_some());
    assert!(layer_color(&app, LAYER_LOCALI_PROGETTO).is_some());
    assert!(doc(&app).app_ids.contains(APP_ZONA) && doc(&app).app_ids.contains(APP_LOCALE));
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {}", history(&app));
    assert_eq!(zones[0].zone.state, ZoneState::Nuovo);
    let hatch = doc(&app).get_entity(zones[0].handle).unwrap();
    assert_eq!(hatch.common().layer, LAYER_NUOVE);
    assert_eq!(hatch.common().color, Color::from_index(ACI_ROSSO));

    // Il secondo comando trova i layer: un solo passo in più, la zona.
    let steps = undo_steps(&app);
    run(&mut app, "AL_NUOVO 6,0 6,3 0.12");
    assert_eq!(zones_in(doc(&app)).len(), 2, "storia: {}", history(&app));
    assert_eq!(undo_steps(&app), steps + 1);
}

#[test]
fn new_wall_proposes_the_last_thickness() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_NUOVO 2,0 2,3 0.12");
    run(&mut app, "AL_NUOVO 6,0 6,3 0.2");

    // Asse e Invio: lo spessore è quello dell'ultima zona nuova.
    run(&mut app, "AL_NUOVO 1,0 1,3");
    assert!(
        history(&app).contains("Spessore del muro <0,2"),
        "storia: {}",
        history(&app)
    );
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 3, "storia: {}", history(&app));
    let last = zones.iter().max_by_key(|z| z.handle.value()).unwrap();
    assert!((last.zone.thickness.unwrap() - 0.2).abs() < 1e-9);
}

#[test]
fn off_plane_walls_are_reported() {
    let mut app = fresh_app();
    let mut entities = case_a(Form::Continua, DrawingUnit::Metri);
    let mut raised = Line::from_points(Vector3::new(0.0, 5.0, 1.0), Vector3::new(4.0, 5.0, 1.0));
    raised.common.layer = LAYER_MURI.to_string();
    entities.push(EntityType::Line(raised));
    load(&mut app, entities, 6);

    run(&mut app, "AL_DEMOLISCI");
    assert!(
        history(&app).contains("1 entità fuori dal piano XY ignorate."),
        "storia: {}",
        history(&app)
    );
}

/// R21: in un layout senza finestra attiva (spazio carta) i comandi si
/// rifiutano e non creano nulla: né domanda dell'unità, né record, né layer,
/// né passi di annullamento.
#[test]
fn paper_space_is_refused() {
    for (command, insunits) in [
        ("AL_DEMOLISCI 4.05,0 4.05,3 N", 6),
        ("AL_NUOVO 2,0 2,3 0.12", 6),
        ("AL_DEMOLISCI", 0),
        ("AL_LOCALE 2,1.5 A", 6),
        ("AL_LOCALE", 0),
        ("AL_AGGIORNA", 6),
        ("AL_PORTA 4.05,1 4.05,1.9 E 2.1", 6),
        ("AL_FINESTRA", 0),
        ("AL_TAGLIO 2,-1 2,4 3,1.5 A-A", 6),
        ("AL_SEZIONE", 6),
        ("AL_PROSPETTO S", 6),
        ("AL_MODELLO3D", 6),
        ("AL_STRATIGRAFIA Elenco", 6),
        ("AL_PARTICOLARE", 6),
    ] {
        let mut app = fresh_app();
        load(
            &mut app,
            case_a(Form::Continua, DrawingUnit::Metri),
            insunits,
        );
        let i = app.active_tab;
        app.tabs[i].scene.set_current_layout("Layout1".to_string());
        assert!(app.tabs[i].scene.session.active_viewport.is_none(), "spazio carta");
        let before = rilievo_snapshot(&app);
        let steps = undo_steps(&app);
        let name = command.split(' ').next().unwrap();

        run(&mut app, command);

        assert!(
            history(&app).contains(&format!(
                "{name}: i comandi di ristrutturazione lavorano solo nello spazio modello."
            )),
            "{command}: {}",
            history(&app)
        );
        assert_eq!(active_command(&app), None, "{command}: nessuna domanda");
        assert!(
            !doc(&app)
                .entities()
                .any(|e| matches!(e, EntityType::Hatch(_))),
            "{command}: nessuna campitura, in nessuno spazio"
        );
        assert!(missing_layers(doc(&app)), "{command}: nessun layer");
        assert_eq!(
            record::read(doc(&app)).unit,
            None,
            "{command}: nessun record"
        );
        assert_eq!(undo_steps(&app), steps, "{command}: nessun passo");
        assert_eq!(app.bim_pending, None);
        assert_eq!(rilievo_snapshot(&app), before);
    }
}

// ---------------------------------------------------------------- AL_STATO

/// Seleziona solo `handles`, come farebbe una selezione fatta a mano.
fn select(app: &mut OpenCADStudio, handles: &[Handle]) {
    let i = app.active_tab;
    app.tabs[i].scene.session.deselect_all();
    for &handle in handles {
        app.tabs[i].scene.select_entity(handle, false);
    }
}

/// La riga di comando riparte vuota: i messaggi letti dopo sono solo quelli del
/// comando appena dato (la storia tiene 64 righe e butta le prime).
fn forget_history(app: &mut OpenCADStudio) {
    app.command_line.history.clear();
}

fn zone_of(app: &OpenCADStudio, handle: Handle) -> Zone {
    let entity = doc(app).get_entity(handle).expect("la zona c'è");
    read_zone(handle, entity).expect("è una zona").zone
}

fn entity_of(app: &OpenCADStudio, handle: Handle) -> EntityType {
    doc(app).get_entity(handle).expect("l'entità c'è").clone()
}

/// Una riga data in un colpo solo a `dispatch_command`, senza passare dal
/// runner degli script: qui `3,20` arriva intero a `dispatch_bim`.
fn dispatch_line(app: &mut OpenCADStudio, line: &str) {
    let task = app.dispatch_command(line);
    app.drive_headless_task(task).expect("nessun dialogo");
    let i = app.active_tab;
    app.finish_pending_history(i);
}

/// Un passo del comando in corso (selezione, Invio) con l'esito pilotato.
fn feed(app: &mut OpenCADStudio, input: StepInput) {
    let task = app.feed_command(input);
    app.drive_headless_task(task).expect("nessun dialogo");
    let i = app.active_tab;
    app.finish_pending_history(i);
}

/// Il caso A in metri con un tramezzo demolito (spessore 0.10) e un muro nuovo
/// (0.12): `(app, demolita, nuova)`. Niente è selezionato.
fn app_with_two_zones() -> (OpenCADStudio, Handle, Handle) {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_DEMOLISCI 4.05,0 4.05,3 N");
    run(&mut app, "AL_NUOVO 6,0 6,3 0.12");
    let (demolita, nuova) = {
        let zones = zones_in(doc(&app));
        assert_eq!(zones.len(), 2, "storia: {}", history(&app));
        let find = |state| zones.iter().find(|z| z.zone.state == state).unwrap().handle;
        (find(ZoneState::Demolito), find(ZoneState::Nuovo))
    };
    select(&mut app, &[]);
    (app, demolita, nuova)
}

#[test]
fn stato_asks_for_objects_then_the_keyword() {
    let (mut app, demolita, _) = app_with_two_zones();

    // Con una selezione chiede subito la parola chiave.
    select(&mut app, &[demolita]);
    forget_history(&mut app);
    run(&mut app, "AL_STATO");
    assert_eq!(active_command(&app), Some("AL_STATO"));
    assert!(
        history(&app).contains("AL_STATO  [Demolito/Nuovo/Varco/Altezza/Spessore]:"),
        "storia: {}",
        history(&app)
    );
    let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
    assert_eq!(active_command(&app), None);

    // Senza selezione raccoglie gli oggetti; poi la parola chiave vale per quelli.
    select(&mut app, &[]);
    forget_history(&mut app);
    run(&mut app, "AL_STATO");
    assert_eq!(active_command(&app), Some("AL_STATO"));
    assert!(
        history(&app).contains("AL_STATO  select objects, then press Enter:"),
        "storia: {}",
        history(&app)
    );
    select(&mut app, &[demolita]);
    feed(&mut app, StepInput::SelectionComplete(vec![demolita]));
    feed(&mut app, StepInput::Enter);
    answer(&mut app, "N");
    let i = app.active_tab;
    app.finish_pending_history(i);
    assert_eq!(active_command(&app), None);
    assert_eq!(zone_of(&app, demolita).state, ZoneState::Nuovo);
}

#[test]
fn stato_switches_to_nuovo() {
    let (mut app, demolita, _) = app_with_two_zones();
    let rilievo = rilievo_snapshot(&app);
    let before_entity = entity_of(&app, demolita);
    let before = zone_of(&app, demolita);
    let rings = zones_in(doc(&app))
        .into_iter()
        .find(|z| z.handle == demolita)
        .unwrap()
        .rings;
    assert_eq!(before.state, ZoneState::Demolito);
    select(&mut app, &[demolita]);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_STATO N");

    assert_eq!(active_command(&app), None);
    let hatch = doc(&app).get_entity(demolita).unwrap();
    assert_eq!(hatch.common().layer, LAYER_NUOVE);
    assert_eq!(hatch.common().color, Color::from_index(ACI_ROSSO));
    let after = zone_of(&app, demolita);
    assert_eq!(after.state, ZoneState::Nuovo);
    assert!(!after.varco);
    // Il resto del record (origine, asse, spessore) resta, e la geometria non si muove.
    assert_eq!(
        after,
        Zone {
            state: ZoneState::Nuovo,
            ..before.clone()
        }
    );
    let rings_after = zones_in(doc(&app))
        .into_iter()
        .find(|z| z.handle == demolita)
        .unwrap()
        .rings;
    assert_eq!(rings_after, rings);
    assert_eq!(undo_steps(&app), steps + 1, "un solo passo");
    assert!(
        history(&app).contains("AL_STATO: 1 zone modificate."),
        "storia: {}",
        history(&app)
    );
    assert_eq!(rilievo_snapshot(&app), rilievo, "il rilievo non si tocca");

    undo(&mut app);
    assert_eq!(
        entity_of(&app, demolita),
        before_entity,
        "annullato per intero"
    );

    // E di nuovo a demolito.
    select(&mut app, &[demolita]);
    run(&mut app, "AL_STATO N");
    run(&mut app, "AL_STATO D");
    let hatch = doc(&app).get_entity(demolita).unwrap();
    assert_eq!(hatch.common().layer, LAYER_DEMOLIZIONI);
    assert_eq!(hatch.common().color, Color::from_index(ACI_GIALLO));
    assert_eq!(zone_of(&app, demolita), before);
}

#[test]
fn stato_varco_only_on_demolished() {
    let (mut app, demolita, nuova) = app_with_two_zones();

    select(&mut app, &[demolita]);
    run(&mut app, "AL_STATO V");
    assert!(zone_of(&app, demolita).varco, "storia: {}", history(&app));
    run(&mut app, "AL_STATO V");
    assert!(!zone_of(&app, demolita).varco, "V inverte");

    // Su una zona nuova: messaggio e nessun cambio, nemmeno un passo di annullamento.
    select(&mut app, &[nuova]);
    let before = entity_of(&app, nuova);
    let steps = undo_steps(&app);
    forget_history(&mut app);
    run(&mut app, "AL_STATO V");
    assert!(
        history(&app).contains("Il varco vale solo per le zone demolite."),
        "storia: {}",
        history(&app)
    );
    assert!(history(&app).contains("AL_STATO: 0 zone modificate."));
    assert!(!zone_of(&app, nuova).varco);
    assert_eq!(entity_of(&app, nuova), before);
    assert_eq!(undo_steps(&app), steps);

    // Mista: la demolita cambia, la nuova no, il messaggio c'è.
    select(&mut app, &[demolita, nuova]);
    forget_history(&mut app);
    run(&mut app, "AL_STATO V");
    assert!(zone_of(&app, demolita).varco);
    assert!(!zone_of(&app, nuova).varco);
    assert!(history(&app).contains("Il varco vale solo per le zone demolite."));
    assert!(history(&app).contains("AL_STATO: 1 zone modificate."));
}

#[test]
fn stato_nuovo_is_never_a_varco() {
    let (mut app, demolita, _) = app_with_two_zones();
    select(&mut app, &[demolita]);
    run(&mut app, "AL_STATO V");
    assert!(zone_of(&app, demolita).varco);

    run(&mut app, "AL_STATO N");
    let nuova = zone_of(&app, demolita);
    assert_eq!(nuova.state, ZoneState::Nuovo);
    assert!(!nuova.varco, "una zona nuova non è un varco");

    // Tornando demolita non riprende il varco di prima.
    run(&mut app, "AL_STATO D");
    let demolita_again = zone_of(&app, demolita);
    assert_eq!(demolita_again.state, ZoneState::Demolito);
    assert!(!demolita_again.varco);
}

#[test]
fn stato_altezza_value() {
    let (mut app, demolita, _) = app_with_two_zones();
    select(&mut app, &[demolita]);
    assert_eq!(zone_of(&app, demolita).height, None);

    // Da script, col punto: il runner passa «3.20» al prompt dell'altezza.
    run(&mut app, "AL_STATO A 3.20");
    assert_eq!(
        zone_of(&app, demolita).height,
        Some(3.20),
        "storia: {}",
        history(&app)
    );

    // Riga intera data a `dispatch_command`: la virgola decimale arriva
    // intera a `dispatch_bim`, che la legge da sé.
    dispatch_line(&mut app, "AL_STATO A 2,70");
    assert_eq!(zone_of(&app, demolita).height, Some(2.70));

    // Dal prompt, come lo scrive Mauro nella riga di comando: «3,20» va al
    // comando prima che il runner lo prenda per un punto.
    run(&mut app, "AL_STATO");
    answer(&mut app, "A");
    assert!(
        history(&app).contains("Altezza:"),
        "storia: {}",
        history(&app)
    );
    let steps = undo_steps(&app);
    let _ = app.update(Message::CommandInput("3,20".to_string()));
    let task = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Submit));
    app.drive_headless_task(task).expect("nessun dialogo");
    let i = app.active_tab;
    app.finish_pending_history(i);
    assert_eq!(
        zone_of(&app, demolita).height,
        Some(3.20),
        "storia: {}",
        history(&app)
    );
    assert_eq!(undo_steps(&app), steps + 1);
    assert_eq!(active_command(&app), None);
}

#[test]
fn stato_spessore_value() {
    let (mut app, _, nuova) = app_with_two_zones();
    select(&mut app, &[nuova]);
    assert_eq!(zone_of(&app, nuova).thickness, Some(0.12));

    run(&mut app, "AL_STATO S 0.30");
    assert_eq!(zone_of(&app, nuova).thickness, Some(0.30));
    dispatch_line(&mut app, "AL_STATO S 0,25");
    assert_eq!(zone_of(&app, nuova).thickness, Some(0.25));
    // Il resto non si tocca.
    assert_eq!(zone_of(&app, nuova).state, ZoneState::Nuovo);
    assert_eq!(zone_of(&app, nuova).height, None);
}

#[test]
fn stato_bad_values_change_nothing() {
    let (mut app, demolita, _) = app_with_two_zones();
    select(&mut app, &[demolita]);
    let before = entity_of(&app, demolita);
    let steps = undo_steps(&app);

    for line in [
        "AL_STATO A 0",
        "AL_STATO A -2",
        "AL_STATO S 0,0",
        "AL_STATO S abc",
        "AL_STATO A 1.234,50",
        "AL_STATO A",
        "AL_STATO S",
        "AL_STATO X",
    ] {
        forget_history(&mut app);
        let revision = app.command_line.error_revision;
        dispatch_line(&mut app, line);
        assert_ne!(
            app.command_line.error_revision,
            revision,
            "{line}: un messaggio d'errore, storia: {}",
            history(&app)
        );
        assert!(
            app.command_line
                .last_error
                .as_deref()
                .is_some_and(|e| e.starts_with("AL_STATO:")),
            "{line}: {:?}",
            app.command_line.last_error
        );
        assert_eq!(entity_of(&app, demolita), before, "{line}: nessun cambio");
        assert_eq!(undo_steps(&app), steps, "{line}: nessun passo");
    }

    // Anche dal prompt: il valore sbagliato non cambia nulla.
    forget_history(&mut app);
    run(&mut app, "AL_STATO A abc");
    assert_eq!(entity_of(&app, demolita), before);
    assert_eq!(undo_steps(&app), steps);
    assert!(
        history(&app).contains("AL_STATO: valore non valido"),
        "storia: {}",
        history(&app)
    );
}

#[test]
fn stato_ignores_non_zones() {
    let (mut app, demolita, _) = app_with_two_zones();
    let rilievo = rilievo_snapshot(&app);
    let (line, _) = rilievo[0].clone();
    select(&mut app, &[line, demolita]);
    forget_history(&mut app);

    run(&mut app, "AL_STATO N");

    assert!(
        history(&app).contains("1 oggetti non sono zone e sono stati ignorati."),
        "storia: {}",
        history(&app)
    );
    assert!(history(&app).contains("AL_STATO: 1 zone modificate."));
    assert_eq!(zone_of(&app, demolita).state, ZoneState::Nuovo);
    assert_eq!(rilievo_snapshot(&app), rilievo, "la LINE resta com'era");

    // Solo rilievo selezionato: messaggi, nessun passo di annullamento.
    select(&mut app, &[line]);
    let steps = undo_steps(&app);
    forget_history(&mut app);
    run(&mut app, "AL_STATO D");
    assert!(history(&app).contains("1 oggetti non sono zone e sono stati ignorati."));
    assert!(history(&app).contains("AL_STATO: 0 zone modificate."));
    assert_eq!(undo_steps(&app), steps);
    assert_eq!(rilievo_snapshot(&app), rilievo);
    assert_eq!(
        doc(&app)
            .entities()
            .filter(|e| matches!(e, EntityType::Line(_)))
            .count(),
        12
    );
}

#[test]
fn stato_without_selection_says_so() {
    let (mut app, demolita, _) = app_with_two_zones();
    let before = entity_of(&app, demolita);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    dispatch_line(&mut app, "AL_STATO N");

    assert_eq!(
        app.command_line.last_error.as_deref(),
        Some("AL_STATO: nessun oggetto selezionato.")
    );
    assert_eq!(entity_of(&app, demolita), before);
    assert_eq!(undo_steps(&app), steps);
}

#[test]
fn stato_many_zones_is_one_undo_step() {
    let (mut app, demolita, nuova) = app_with_two_zones();
    select(&mut app, &[demolita, nuova]);
    let (before_d, before_n) = (entity_of(&app, demolita), entity_of(&app, nuova));
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_STATO A 2.70");

    assert_eq!(zone_of(&app, demolita).height, Some(2.70));
    assert_eq!(zone_of(&app, nuova).height, Some(2.70));
    assert!(history(&app).contains("AL_STATO: 2 zone modificate."));
    assert_eq!(undo_steps(&app), steps + 1);
    undo(&mut app);
    assert_eq!(entity_of(&app, demolita), before_d);
    assert_eq!(entity_of(&app, nuova), before_n);
}

#[test]
fn stato_already_in_that_state_is_not_a_change() {
    let (mut app, demolita, nuova) = app_with_two_zones();
    select(&mut app, &[demolita]);
    let before = entity_of(&app, demolita);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_STATO D");
    assert!(history(&app).contains("AL_STATO: 0 zone modificate."));
    assert_eq!(entity_of(&app, demolita), before);
    assert_eq!(undo_steps(&app), steps, "nessun passo se nulla cambia");

    // Con una demolita e una nuova selezionate, solo la nuova cambia.
    select(&mut app, &[demolita, nuova]);
    forget_history(&mut app);
    run(&mut app, "AL_STATO D");
    assert!(history(&app).contains("AL_STATO: 1 zone modificate."));
    assert_eq!(zone_of(&app, nuova).state, ZoneState::Demolito);
    assert_eq!(undo_steps(&app), steps + 1);
}

#[test]
fn stato_keeps_other_applications_xdata() {
    let (mut app, demolita, _) = app_with_two_zones();
    let i = app.active_tab;
    let mut other = ExtendedDataRecord::new("ALTRA_APP");
    other.add_value(XDataValue::Integer16(7));
    app.tabs[i]
        .scene
        .session
        .document
        .get_entity_mut(demolita)
        .unwrap()
        .common_mut()
        .extended_data
        .add_record(other.clone());
    select(&mut app, &[demolita]);

    run(&mut app, "AL_STATO N");

    let entity = entity_of(&app, demolita);
    let data = &entity.common().extended_data;
    assert_eq!(data.get_record("ALTRA_APP"), Some(&other));
    assert_eq!(
        data.records()
            .iter()
            .filter(|r| r.application_name == APP_ZONA)
            .count(),
        1,
        "un solo record di zona"
    );
    assert_eq!(zone_of(&app, demolita).state, ZoneState::Nuovo);
}

#[test]
fn stato_skips_zones_on_locked_layers() {
    let (mut app, demolita, nuova) = app_with_two_zones();
    let i = app.active_tab;
    app.tabs[i]
        .scene
        .session
        .document
        .layers
        .get_mut(LAYER_DEMOLIZIONI)
        .unwrap()
        .flags
        .locked = true;
    select(&mut app, &[demolita, nuova]);
    let before = entity_of(&app, demolita);
    forget_history(&mut app);

    run(&mut app, "AL_STATO A 2.70");

    assert_eq!(entity_of(&app, demolita), before, "layer bloccato");
    assert_eq!(zone_of(&app, nuova).height, Some(2.70));
    assert!(
        history(&app).contains("Zone su layer bloccati ignorate: 1."),
        "storia: {}",
        history(&app)
    );
    assert!(history(&app).contains("AL_STATO: 1 zone modificate."));
}

/// R21 anche per `AL_STATO`: fuori dallo spazio modello si rifiuta e non si cambia nulla.
#[test]
fn stato_is_refused_outside_model_space() {
    let (mut app, demolita, _) = app_with_two_zones();
    let i = app.active_tab;
    let before = entity_of(&app, demolita);
    let steps = undo_steps(&app);
    app.tabs[i].scene.set_current_layout("Layout1".to_string());
    assert!(app.tabs[i].scene.session.active_viewport.is_none(), "spazio carta");

    for command in ["AL_STATO N", "AL_STATO"] {
        select(&mut app, &[demolita]);
        forget_history(&mut app);
        run(&mut app, command);
        assert!(
            history(&app).contains(
                "AL_STATO: i comandi di ristrutturazione lavorano solo nello spazio modello."
            ),
            "{command}: {}",
            history(&app)
        );
        assert_eq!(active_command(&app), None, "{command}: nessuna domanda");
        assert_eq!(undo_steps(&app), steps, "{command}: nessun passo");
    }
    app.tabs[i].scene.set_current_layout("Model".to_string());
    assert_eq!(entity_of(&app, demolita), before);
}

/// Una zona letta da un DWG tiene il suo XDATA anche nel blocco grezzo
/// (`raw_dwg_eed`): cambiarla deve scartarlo, o un salvataggio e una riapertura
/// riporterebbero lo stato di prima.
#[test]
fn stato_survives_a_dwg_save_and_reload() {
    let (app, _, _) = app_with_two_zones();
    let bytes = document::DwgWriter::write_to_vec(doc(&app)).unwrap();
    let loaded = document::DwgReader::from_stream(Cursor::new(bytes))
        .read()
        .unwrap();
    let zone_handle = zones_in(&loaded)
        .into_iter()
        .find(|z| z.zone.state == ZoneState::Demolito)
        .expect("la zona demolita nel DWG")
        .handle;
    assert!(
        !loaded
            .get_entity(zone_handle)
            .unwrap()
            .common()
            .extended_data
            .raw_dwg_eed
            .is_empty(),
        "la zona letta da DWG porta il blocco grezzo (altrimenti la prova non dice nulla)"
    );

    // Un'altra sessione apre quel DWG e cambia la zona.
    let mut app = fresh_app();
    let i = app.active_tab;
    app.tabs[i].scene.session.document = loaded;
    app.tabs[i].scene.rebuild_derived_caches();
    select(&mut app, &[zone_handle]);
    run(&mut app, "AL_STATO N");
    run(&mut app, "AL_STATO A 2.70");
    run(&mut app, "AL_STATO S 0.20");
    let now = zone_of(&app, zone_handle);
    assert_eq!(now.state, ZoneState::Nuovo, "storia: {}", history(&app));

    // Salva in DWG e riapre: la zona è nuova, con altezza e spessore nuovi.
    let bytes = document::DwgWriter::write_to_vec(doc(&app)).unwrap();
    let reread = document::DwgReader::from_stream(Cursor::new(bytes))
        .read()
        .unwrap();
    let found = zones_in(&reread)
        .into_iter()
        .find(|z| z.handle == zone_handle)
        .expect("la zona dopo il salvataggio");
    assert_eq!(found.zone.state, ZoneState::Nuovo, "non torna demolita");
    assert_eq!(found.zone.height, Some(2.70));
    assert_eq!(found.zone.thickness, Some(0.20));
    assert!(!found.zone.varco);
    let hatch = reread.get_entity(zone_handle).unwrap();
    assert_eq!(hatch.common().layer, LAYER_NUOVE);
    assert_eq!(hatch.common().color, Color::from_index(ACI_ROSSO));
    assert!(!missing_layers(&reread));
}

/// Dopo un PURGE un disegno con sole zone demolite non ha più `AL-NUOVE` (e
/// viceversa): `AL_STATO` che sposta una zona su un layer assente lo ricrea nello
/// stesso passo di annullamento, e un solo annullamento riporta zona e tabella
/// dei layer come prima.
#[test]
fn stato_recreates_a_purged_target_layer_in_the_same_undo_step() {
    for (command, to_state, purged, aci) in [
        ("AL_STATO N", ZoneState::Nuovo, LAYER_NUOVE, ACI_ROSSO),
        (
            "AL_STATO D",
            ZoneState::Demolito,
            LAYER_DEMOLIZIONI,
            ACI_GIALLO,
        ),
    ] {
        let (mut app, demolita, nuova) = app_with_two_zones();
        // Resta una sola zona, dell'altro stato: il layer di arrivo è vuoto.
        let (handle, gone) = match to_state {
            ZoneState::Nuovo => (demolita, nuova),
            ZoneState::Demolito => (nuova, demolita),
        };
        let i = app.active_tab;
        app.tabs[i].scene.session.document.remove_entity(gone);
        let _ = app.tabs[i].scene.session.document.layers.remove(purged);
        assert!(
            doc(&app).layers.get(purged).is_none(),
            "{command}: layer tolto"
        );
        let before = entity_of(&app, handle);
        let was_missing = missing_layers(doc(&app));
        assert!(was_missing);
        select(&mut app, &[handle]);
        let steps = undo_steps(&app);

        run(&mut app, command);

        assert_eq!(
            zone_of(&app, handle).state,
            to_state,
            "{command}: storia: {}",
            history(&app)
        );
        assert_eq!(
            layer_color(&app, purged),
            Some(Color::from_index(aci)),
            "{command}: il layer c'è di nuovo, col suo colore"
        );
        assert_eq!(
            doc(&app).get_entity(handle).unwrap().common().layer,
            purged,
            "{command}: la zona sta sul layer"
        );
        assert!(
            !missing_layers(doc(&app)),
            "{command}: layer e APPID a posto"
        );
        assert_eq!(undo_steps(&app), steps + 1, "{command}: un solo passo");

        undo(&mut app);
        assert_eq!(entity_of(&app, handle), before, "{command}: zona com'era");
        assert!(
            doc(&app).layers.get(purged).is_none(),
            "{command}: lo stesso annullamento toglie il layer ricreato"
        );
        assert_eq!(missing_layers(doc(&app)), was_missing);
    }
}

/// Se nessuna zona cambia, il layer mancante non si ricrea e non nasce un passo.
#[test]
fn stato_without_a_change_does_not_create_layers() {
    let (mut app, demolita, _) = app_with_two_zones();
    let i = app.active_tab;
    let _ = app.tabs[i].scene.session.document.layers.remove(LAYER_NUOVE);
    select(&mut app, &[demolita]);
    let steps = undo_steps(&app);

    run(&mut app, "AL_STATO D");

    assert!(doc(&app).layers.get(LAYER_NUOVE).is_none());
    assert_eq!(undo_steps(&app), steps);
}

/// Il caso A in centimetri (`INSUNITS` 5) con il tramezzo demolito,
/// selezionato: `(app, zona)`.
fn app_with_a_zone_in_centimetres() -> (OpenCADStudio, Handle) {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Centimetri), 5);
    run(&mut app, "AL_DEMOLISCI 405,0 405,300 N");
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {}", history(&app));
    let zone = zones[0].handle;
    select(&mut app, &[zone]);
    (app, zone)
}

/// Spec parte 2, §3: anche `AL_STATO Altezza` ripete l'altezza digitata con
/// l'unità e in metri, con la regola di `AL_ALTEZZA`. In centimetri «270» è
/// 2,70 m e non avvisa.
#[test]
fn stato_altezza_echo_centimetres_without_warning() {
    let (mut app, zone) = app_with_a_zone_in_centimetres();
    forget_history(&mut app);

    run(&mut app, "AL_STATO A 270");

    let log = history(&app);
    assert_eq!(zone_of(&app, zone).height, Some(270.0), "storia: {log}");
    assert!(log.contains("altezza 270 cm = 2,70 m"), "storia: {log}");
    assert!(!log.contains("fuori dall'intervallo"), "storia: {log}");
    assert!(log.contains("AL_STATO: 1 zone modificate."), "storia: {log}");
}

/// In centimetri «2.7» è 2,7 cm: l'avviso di intervallo, e il valore scritto
/// lo stesso (un avviso, non un blocco).
#[test]
fn stato_altezza_echo_out_of_range_warns_in_centimetres() {
    let (mut app, zone) = app_with_a_zone_in_centimetres();
    forget_history(&mut app);

    run(&mut app, "AL_STATO A 2.7");

    let log = history(&app);
    assert_eq!(zone_of(&app, zone).height, Some(2.7), "storia: {log}");
    assert!(log.contains("altezza 2,7 cm = 0,03 m"), "storia: {log}");
    assert!(
        log.contains(&Notice::AltezzaFuoriIntervallo { value_m: 0.027 }.text()),
        "storia: {log}"
    );
}

#[test]
fn stato_altezza_echo_metres() {
    let (mut app, demolita, _) = app_with_two_zones();
    select(&mut app, &[demolita]);
    forget_history(&mut app);

    run(&mut app, "AL_STATO A 3.00");

    let log = history(&app);
    assert_eq!(zone_of(&app, demolita).height, Some(3.0), "storia: {log}");
    assert!(log.contains("AL_STATO: altezza 3,00 m"), "storia: {log}");
    assert!(!log.contains("fuori dall'intervallo"), "storia: {log}");
}

/// Unità non nota (`INSUNITS` 0, nessun record): l'altezza si scrive com'era
/// prima, senza fermare `AL_STATO` per chiedere l'unità; una riga dice che
/// l'eco in metri e il controllo dell'intervallo mancano. Gli altri cambi di
/// stato non parlano dell'unità.
#[test]
fn stato_altezza_echo_unknown_unit_applies_and_notes() {
    let (mut app, demolita, _) = app_with_two_zones();
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.insertion_units = 0;
    assert_eq!(record::read(doc(&app)).unit, None);
    select(&mut app, &[demolita]);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_STATO A 2.70");

    let log = history(&app);
    assert_eq!(zone_of(&app, demolita).height, Some(2.7), "storia: {log}");
    assert_eq!(active_command(&app), None, "nessuna domanda dell'unità");
    assert_eq!(app.bim_pending, None);
    assert_eq!(undo_steps(&app), steps + 1);
    assert!(
        log.contains("AL_STATO: unità del disegno non nota (INSUNITS = 0)"),
        "storia: {log}"
    );
    assert!(!log.contains("altezza 2,70 m"), "storia: {log}");
    assert!(log.contains("AL_STATO: 1 zone modificate."), "storia: {log}");
    assert_eq!(record::read(doc(&app)).unit, None);
    assert_eq!(doc(&app).header.insertion_units, 0);

    forget_history(&mut app);
    run(&mut app, "AL_STATO N");
    let log = history(&app);
    assert_eq!(zone_of(&app, demolita).state, ZoneState::Nuovo, "storia: {log}");
    assert!(!log.contains("unità"), "storia: {log}");
    assert_eq!(active_command(&app), None);
}

// --------------------------------------------------------------- AL_ESTRAI

/// Una cartella nuova sotto la cartella temporanea, tolta a fine test. Il
/// percorso non ha spazi: il runner degli script divide la riga sugli spazi.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "archline_bim_app_{tag}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            !dir.to_string_lossy().contains(' '),
            "cartella temporanea con spazi: {}",
            dir.display()
        );
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// I tre DWG estratti per il disegno `base`, nell'ordine in cui si scrivono:
/// stato di fatto, demolizioni e costruzioni, stato di progetto.
fn extracted_paths(dir: &Path, base: &str) -> Vec<PathBuf> {
    [
        Elaborato::StatoDiFatto,
        Elaborato::DemolizioniCostruzioni,
        Elaborato::StatoDiProgetto,
    ]
    .into_iter()
    .map(|elaborato| dir.join(file_name(base, elaborato)))
    .collect()
}

/// Il nome del tab attivo: il nome di base dei file di un disegno mai salvato.
fn tab_title(app: &OpenCADStudio) -> String {
    app.tabs[app.active_tab].tab_title.clone()
}

fn dwg_count(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dwg"))
        })
        .count()
}

const MARKER: &[u8] = b"segno: da non sovrascrivere";

/// Sostituisce il contenuto dei file con un segno: un file riscritto non lo ha
/// più, anche se la data di modifica non cambiasse.
fn mark(paths: &[PathBuf]) {
    for path in paths {
        std::fs::write(path, MARKER).unwrap();
    }
}

fn marked(path: &Path) -> bool {
    std::fs::read(path).unwrap() == MARKER
}

fn mtimes(paths: &[PathBuf]) -> Vec<std::time::SystemTime> {
    paths
        .iter()
        .map(|path| std::fs::metadata(path).unwrap().modified().unwrap())
        .collect()
}

/// Un messaggio dell'interfaccia, come da un clic nella finestra.
fn send(app: &mut OpenCADStudio, message: Message) {
    let _ = app.update(message);
}

fn bim(app: &mut OpenCADStudio, message: BimMsg) {
    send(app, Message::Bim(message));
}

fn pick_folder(app: &mut OpenCADStudio, dir: &Path) {
    bim(app, BimMsg::Picked(Some(dir.to_path_buf())));
}

#[test]
fn scripted_extract_writes_three_files() {
    let tmp = TempDir::new("scritti");
    let (mut app, _, _) = app_with_two_zones();
    let before = rilievo_snapshot(&app);
    let zones = zones_in(doc(&app)).len();
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));

    let history = history(&app);
    for path in extracted_paths(tmp.path(), &tab_title(&app)) {
        assert!(path.is_file(), "{}: storia: {history}", path.display());
        crate::io::load_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
    assert_eq!(dwg_count(tmp.path()), 3, "storia: {history}");
    assert!(
        history.contains(&format!(
            "AL_ESTRAI: scritti 3 file in {}.",
            tmp.path().display()
        )),
        "storia: {history}"
    );
    // Il layer proposto (il più frequente dei muri) non si ricorda da script.
    assert_eq!(record::read(doc(&app)).new_walls_layer, None);
    assert!(!history.contains("esistono già"), "un giro solo: {history}");
    // Da script nessuna finestra e nessun comando che resta aperto.
    assert_eq!(app.active_modal, None);
    assert_eq!(active_command(&app), None);
    // Estrarre non tocca il disegno.
    assert_eq!(rilievo_snapshot(&app), before);
    assert_eq!(zones_in(doc(&app)).len(), zones);
    assert_eq!(undo_steps(&app), steps);
}

#[test]
fn scripted_extract_never_overwrites() {
    let tmp = TempDir::new("rifiuto");
    let (mut app, _, _) = app_with_two_zones();
    let line = format!("AL_ESTRAI {}", tmp.path().display());
    run(&mut app, &line);
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    assert!(
        paths.iter().all(|path| path.is_file()),
        "storia: {}",
        history(&app)
    );
    mark(&paths);
    let before = mtimes(&paths);
    forget_history(&mut app);

    run(&mut app, &line);

    let history = history(&app);
    assert!(
        history.contains("AL_ESTRAI: i file esistono già: "),
        "storia: {history}"
    );
    assert!(
        history.contains("Niente è stato scritto."),
        "storia: {history}"
    );
    assert!(!history.contains("AL_ESTRAI: scritti"), "storia: {history}");
    assert_eq!(mtimes(&paths), before, "date di modifica invariate");
    assert!(paths.iter().all(|path| marked(path)), "file non riscritti");
}

/// Fix finale, punto 2: con file esistenti il primo OK avvisa, mostra la
/// casella «Sovrascrivi i file esistenti» (spenta) e il pulsante diventa
/// «Sovrascrivi»; un secondo OK senza casella (doppio clic) non scrive nulla.
/// Solo con la casella accesa i file si riscrivono.
#[test]
fn dialog_flow_overwrite_needs_the_checkbox() {
    let tmp = TempDir::new("finestra");
    let (mut app, _, _) = app_with_two_zones();
    let paths = extracted_paths(tmp.path(), &tab_title(&app));

    // Senza script AL_ESTRAI apre la finestra, con i suoi valori iniziali.
    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(app.active_modal, Some(ModalKind::BimExtract));
    {
        let dialog = app.bim_extract.as_ref().expect("finestra aperta");
        assert_eq!(dialog.dir, None, "disegno mai salvato: nessuna cartella");
        assert!(dialog.fatto && dialog.comparativa && dialog.progetto);
        assert_eq!(
            dialog.layer, LAYER_MURI,
            "nessun layer nel record: il più frequente dei muri"
        );
        assert!(
            dialog.layers.iter().any(|layer| layer == LAYER_MURI),
            "{:?}",
            dialog.layers
        );
        assert!(
            !dialog.layers.iter().any(|layer| layer.starts_with("AL-")),
            "{:?}",
            dialog.layers
        );
        assert!(!dialog.files_exist && !dialog.overwrite);
        assert_eq!(dialog.ok_label(), "OK");
    }
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Ok);
    assert!(
        paths.iter().all(|path| path.is_file()),
        "storia: {}",
        history(&app)
    );
    assert_eq!(app.active_modal, None, "OK chiude la finestra");
    assert!(app.bim_extract.is_none());
    mark(&paths);
    let before = mtimes(&paths);

    // Nuova apertura, stessa cartella: il primo OK avvisa e non scrive.
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    forget_history(&mut app);
    bim(&mut app, BimMsg::Ok);
    assert_eq!(
        app.active_modal,
        Some(ModalKind::BimExtract),
        "resta aperta"
    );
    let dialog = app.bim_extract.as_ref().expect("finestra aperta");
    assert!(dialog.files_exist);
    assert!(!dialog.overwrite, "la casella nasce spenta");
    assert_eq!(dialog.note(), Some(OVERWRITE_NOTE));
    assert_eq!(dialog.ok_label(), OVERWRITE_BUTTON);
    assert!(!dialog.can_ok(), "senza casella «Sovrascrivi» è spento");
    assert!(paths.iter().all(|path| marked(path)), "niente scritto");
    assert!(
        !history(&app).contains("esistono già"),
        "l'avviso sta nella finestra: {}",
        history(&app)
    );

    // Il secondo OK, senza la casella (doppio clic): ancora niente.
    bim(&mut app, BimMsg::Ok);
    assert_eq!(app.active_modal, Some(ModalKind::BimExtract));
    assert!(paths.iter().all(|path| marked(path)), "niente scritto");
    assert_eq!(mtimes(&paths), before, "date di modifica invariate");
    assert!(!history(&app).contains("AL_ESTRAI: scritti"));

    // Con la casella accesa «Sovrascrivi» riscrive e chiude.
    bim(&mut app, BimMsg::Overwrite(true));
    assert!(app.bim_extract.as_ref().unwrap().can_ok());
    bim(&mut app, BimMsg::Ok);
    assert!(
        paths.iter().all(|path| !marked(path)),
        "riscritti; storia: {}",
        history(&app)
    );
    assert_eq!(app.active_modal, None);
    assert!(app.bim_extract.is_none());
}

/// La casella si spegne quando cambia ciò che si scrive: un'altra cartella
/// (avviso via, pulsante di nuovo OK), un elaborato in più o in meno (lo
/// stesso), un altro layer dei muri nuovi (l'avviso resta: stessi file).
#[test]
fn dialog_overwrite_checkbox_resets_when_the_choice_changes() {
    let tmp = TempDir::new("casella");
    let other = TempDir::new("casella-altrove");
    let (mut app, _, _) = app_with_two_zones();
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));
    assert!(paths.iter().all(|path| path.is_file()));
    mark(&paths);

    let dialog = |app: &OpenCADStudio| app.bim_extract.clone().expect("finestra aperta");
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Ok);
    bim(&mut app, BimMsg::Overwrite(true));
    assert!(dialog(&app).overwrite);

    // Altra cartella: casella spenta, avviso via.
    pick_folder(&mut app, other.path());
    let d = dialog(&app);
    assert!(!d.overwrite && !d.files_exist, "{d:?}");
    assert_eq!(d.ok_label(), "OK");

    // Di nuovo la cartella con i file: l'avviso torna, con la casella spenta.
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Ok);
    assert!(dialog(&app).files_exist && !dialog(&app).overwrite);
    assert!(paths.iter().all(|path| marked(path)), "niente scritto");

    // Un altro layer: la casella si spegne, l'avviso resta.
    bim(&mut app, BimMsg::Overwrite(true));
    bim(&mut app, BimMsg::Layer("MURI-NUOVI".to_string()));
    let d = dialog(&app);
    assert!(d.files_exist && !d.overwrite, "{d:?}");
    bim(&mut app, BimMsg::Ok);
    assert!(paths.iter().all(|path| marked(path)), "niente scritto");

    // Un elaborato tolto: casella e avviso via.
    bim(&mut app, BimMsg::Overwrite(true));
    bim(&mut app, BimMsg::Toggle(Elaborato::StatoDiFatto));
    let d = dialog(&app);
    assert!(!d.overwrite && !d.files_exist, "{d:?}");
    assert!(paths.iter().all(|path| marked(path)), "niente scritto");
}

/// Le caselle scelgono i file; cambiarle dopo l'avviso chiede di nuovo conferma.
#[test]
fn dialog_toggles_choose_the_files() {
    let tmp = TempDir::new("caselle");
    let (mut app, _, _) = app_with_two_zones();
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    for elaborato in [
        Elaborato::StatoDiFatto,
        Elaborato::DemolizioniCostruzioni,
        Elaborato::StatoDiProgetto,
    ] {
        bim(&mut app, BimMsg::Toggle(elaborato));
    }
    // Nessuna casella: OK non fa nulla.
    bim(&mut app, BimMsg::Ok);
    assert_eq!(app.active_modal, Some(ModalKind::BimExtract));
    assert_eq!(dwg_count(tmp.path()), 0);

    bim(&mut app, BimMsg::Toggle(Elaborato::DemolizioniCostruzioni));
    bim(&mut app, BimMsg::Ok);
    assert!(!paths[0].exists(), "stato di fatto non chiesto");
    assert!(paths[1].is_file(), "storia: {}", history(&app));
    assert_eq!(app.active_modal, None);

    // Tutte e tre: il file della comparativa c'è già, si chiede conferma; una
    // casella cambiata dopo l'avviso la ritira.
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Ok);
    assert!(app.bim_extract.as_ref().unwrap().files_exist);
    assert!(!paths[0].exists(), "niente scritto prima della conferma");
    bim(&mut app, BimMsg::Toggle(Elaborato::StatoDiProgetto));
    assert!(!app.bim_extract.as_ref().unwrap().files_exist);
    assert_eq!(app.bim_extract.as_ref().unwrap().note(), None);
}

#[test]
fn dialog_remembers_the_new_walls_layer() {
    let tmp = TempDir::new("layer");
    let (mut app, _, _) = app_with_two_zones();
    let steps = undo_steps(&app);

    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Layer(LAYER_MURI.to_string()));
    bim(&mut app, BimMsg::Ok);
    assert!(app.bim_extract.is_none(), "storia: {}", history(&app));
    assert_eq!(
        record::read(doc(&app)).new_walls_layer.as_deref(),
        Some(LAYER_MURI)
    );
    assert_eq!(undo_steps(&app), steps + 1, "un passo di annullamento a sé");

    // Riaperta, la finestra lo propone; lo stesso layer non apre un altro passo.
    let other = TempDir::new("layer-di-nuovo");
    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(app.bim_extract.as_ref().unwrap().layer, LAYER_MURI);
    pick_folder(&mut app, other.path());
    bim(&mut app, BimMsg::Ok);
    assert!(app.bim_extract.is_none(), "storia: {}", history(&app));
    assert_eq!(dwg_count(other.path()), dwg_count(tmp.path()));
    assert_eq!(undo_steps(&app), steps + 1);

    undo(&mut app);
    assert_eq!(record::read(doc(&app)).new_walls_layer, None);
}

#[test]
fn dialog_cancel_writes_nothing() {
    let tmp = TempDir::new("annulla");
    let (mut app, _, _) = app_with_two_zones();
    let steps = undo_steps(&app);

    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Layer(LAYER_MURI.to_string()));
    bim(&mut app, BimMsg::Cancel);
    assert_eq!(app.active_modal, None);
    assert!(app.bim_extract.is_none());

    // La X e Esc passano da CloseModal: stessa pulizia.
    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(app.active_modal, Some(ModalKind::BimExtract));
    send(&mut app, Message::CloseModal);
    assert_eq!(app.active_modal, None);
    assert!(app.bim_extract.is_none());

    // A finestra chiusa una cartella scelta in ritardo e OK non fanno nulla.
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Ok);
    assert!(app.bim_extract.is_none());
    assert_eq!(dwg_count(tmp.path()), 0);
    assert_eq!(record::read(doc(&app)).new_walls_layer, None);
    assert_eq!(undo_steps(&app), steps);
}

/// Un disegno salvato: la finestra parte dalla sua cartella e i file prendono
/// il suo nome.
#[test]
fn dialog_starts_in_the_drawing_folder() {
    let tmp = TempDir::new("cartella");
    let (mut app, _, _) = app_with_two_zones();
    let i = app.active_tab;
    app.tabs[i].current_path = Some(tmp.path().join("casa rilievo.dwg"));

    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(
        app.bim_extract.as_ref().unwrap().dir.as_deref(),
        Some(tmp.path())
    );
    bim(&mut app, BimMsg::Ok);

    for path in extracted_paths(tmp.path(), "casa rilievo") {
        assert!(
            path.is_file(),
            "{}: storia: {}",
            path.display(),
            history(&app)
        );
    }
}

/// Una linea nello spazio carta del layout: l'estrazione non la porta e lo
/// dice con un avviso `NonCopiata` («Layout <nome> <handle> non copiata…»).
/// Restituisce la parte finale, fissa, di quella riga.
fn add_paper_space_line(app: &mut OpenCADStudio) -> String {
    let i = app.active_tab;
    let doc = &mut app.tabs[i].scene.session.document;
    let paper = doc.header.paper_space_block_handle;
    assert!(!paper.is_null(), "il disegno ha uno spazio carta");
    let mut note = Line::from_points(Vector3::ZERO, Vector3::UNIT_X);
    note.common.owner_handle = paper;
    doc.add_entity(EntityType::Line(note)).unwrap();
    format!("{paper:X} non copiata nel DWG estratto.")
}

/// `then` compare nella storia dopo `first`.
fn comes_after(history: &str, first: &str, then: &str) -> bool {
    matches!((history.find(first), history.find(then)), (Some(a), Some(b)) if a < b)
}

/// Da riga di comando, dopo «scritti n file» una riga per ogni avviso.
#[test]
fn scripted_extract_reports_the_notices() {
    let tmp = TempDir::new("avvisi");
    let (mut app, _, _) = app_with_two_zones();
    let notice = add_paper_space_line(&mut app);
    forget_history(&mut app);

    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));

    let history = history(&app);
    assert!(
        comes_after(&history, "AL_ESTRAI: scritti ", &notice),
        "storia: {history}"
    );
    assert!(history.contains("Layout "), "storia: {history}");
}

/// Dalla finestra lo stesso rapporto, con i suoi avvisi.
#[test]
fn dialog_extract_reports_the_notices() {
    let tmp = TempDir::new("avvisi-finestra");
    let (mut app, _, _) = app_with_two_zones();
    let notice = add_paper_space_line(&mut app);
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    forget_history(&mut app);

    bim(&mut app, BimMsg::Ok);

    assert!(app.bim_extract.is_none());
    let history = history(&app);
    assert!(
        comes_after(&history, "AL_ESTRAI: scritti ", &notice),
        "storia: {history}"
    );
}

/// Un file che non si può scrivere (al suo posto c'è una cartella). Se si
/// ferma dopo il primo file, la riga di comando dice quale file e quali sono
/// già stati scritti, e gli avvisi seguono: valgono per i file rimasti. Se si
/// ferma al primo, niente è stato scritto e non ci sono avvisi da dare.
#[test]
fn dialog_reports_a_write_error() {
    let tmp = TempDir::new("errore");
    let (mut app, _, _) = app_with_two_zones();
    let notice = add_paper_space_line(&mut app);
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    std::fs::create_dir(&paths[1]).unwrap();

    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Ok);
    assert!(app.bim_extract.as_ref().unwrap().files_exist);
    assert!(!paths[0].exists());
    forget_history(&mut app);
    bim(&mut app, BimMsg::Overwrite(true));
    bim(&mut app, BimMsg::Ok);

    assert!(app.bim_extract.is_none());
    assert_eq!(app.active_modal, None);
    assert!(paths[0].is_file());
    let partial = history(&app);
    let error = format!(
        "AL_ESTRAI: scrittura non riuscita: {}: ",
        paths[1].display()
    );
    assert!(comes_after(&partial, &error, &notice), "storia: {partial}");
    let written = paths[0].file_name().unwrap().to_string_lossy();
    assert!(
        partial.contains(&format!("(già scritti prima dell'errore: {written}).")),
        "storia: {partial}"
    );
    assert!(!partial.contains("AL_ESTRAI: scritti"), "storia: {partial}");

    // Si ferma al primo file: niente scritto, nessun avviso.
    std::fs::remove_file(&paths[0]).unwrap();
    std::fs::create_dir(&paths[0]).unwrap();
    std::fs::remove_dir(&paths[1]).unwrap();
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Ok);
    assert!(app.bim_extract.as_ref().unwrap().files_exist);
    forget_history(&mut app);
    bim(&mut app, BimMsg::Overwrite(true));
    bim(&mut app, BimMsg::Ok);

    assert!(app.bim_extract.is_none());
    assert!(!paths[1].exists(), "il secondo file non si scrive");
    let refused = history(&app);
    assert!(
        refused.contains(&format!(
            "AL_ESTRAI: scrittura non riuscita: {}: ",
            paths[0].display()
        )),
        "storia: {refused}"
    );
    assert!(
        refused.contains("Niente è stato scritto."),
        "storia: {refused}"
    );
    assert!(!refused.contains(&notice), "storia: {refused}");
}

#[test]
fn extract_refuses_a_missing_folder() {
    let tmp = TempDir::new("manca");
    let missing = tmp.path().join("non-esiste");
    let (mut app, _, _) = app_with_two_zones();
    forget_history(&mut app);

    run(&mut app, &format!("AL_ESTRAI {}", missing.display()));

    let history = history(&app);
    assert!(
        history.contains(&format!(
            "AL_ESTRAI: la cartella {} non esiste.",
            missing.display()
        )),
        "storia: {history}"
    );
    assert!(!missing.exists(), "nessuna cartella creata");
    assert_eq!(dwg_count(tmp.path()), 0);
}

/// Da script, `AL_ESTRAI` senza cartella la chiede in riga di comando; un Invio
/// a vuoto non scrive nulla.
#[test]
fn script_prompts_for_the_folder() {
    let (mut app, _, _) = app_with_two_zones();
    app.scripted_dispatch = true;
    forget_history(&mut app);

    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(active_command(&app), Some("AL_ESTRAI"));
    assert_eq!(app.active_modal, None);
    assert!(
        history(&app).contains("Cartella di destinazione:"),
        "storia: {}",
        history(&app)
    );

    feed(&mut app, StepInput::Enter);
    app.scripted_dispatch = false;
    assert_eq!(active_command(&app), None);
    assert!(
        history(&app).contains("AL_ESTRAI: nessuna cartella indicata."),
        "storia: {}",
        history(&app)
    );
}

/// In un file .scr la riga dopo `AL_ESTRAI` è la cartella intera, spazi
/// compresi.
#[test]
fn script_file_line_is_the_whole_folder() {
    let tmp = TempDir::new("scr");
    let dir = tmp.path().join("Casa Rossi");
    std::fs::create_dir(&dir).unwrap();
    let (mut app, _, _) = app_with_two_zones();

    for line in ["AL_ESTRAI".to_string(), dir.display().to_string()] {
        let task = app.feed_scripted_line(&line);
        app.drive_headless_task(task).expect("nessun dialogo");
    }

    for path in extracted_paths(&dir, &tab_title(&app)) {
        assert!(
            path.is_file(),
            "{}: storia: {}",
            path.display(),
            history(&app)
        );
    }
    assert_eq!(active_command(&app), None);
}

/// Senza unità (INSUNITS = 0) la si chiede prima della finestra.
#[test]
fn extract_asks_the_unit_before_the_dialog() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Centimetri), 0);

    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(active_command(&app), Some("AL_UNITA"));
    assert_eq!(app.active_modal, None);

    answer(&mut app, "CM");
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Centimetri));
    assert_eq!(app.active_modal, Some(ModalKind::BimExtract));
}

/// Uno script risponde all'unità e poi dà la cartella, nella stessa riga.
#[test]
fn script_answers_the_unit_then_the_folder() {
    let tmp = TempDir::new("unita");
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Millimetri), 0);

    run(&mut app, &format!("AL_ESTRAI MM {}", tmp.path().display()));

    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Millimetri));
    for path in extracted_paths(tmp.path(), &tab_title(&app)) {
        assert!(
            path.is_file(),
            "{}: storia: {}",
            path.display(),
            history(&app)
        );
    }
}

#[test]
fn extract_refuses_inches() {
    let tmp = TempDir::new("pollici");
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 1);

    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));
    dispatch_line(&mut app, "AL_ESTRAI");

    assert!(
        history(&app).contains("Unità del disegno non supportata (INSUNITS = 1)"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(app.active_modal, None, "nessuna finestra");
    assert_eq!(dwg_count(tmp.path()), 0);
}

// ------------------------------------------------- AL_ESTRAI, stato di progetto

/// Il record con il layer dei muri nuovi `layer`, scritto senza passare dai
/// comandi (come in un disegno riaperto).
fn remember_layer(app: &mut OpenCADStudio, layer: &str) {
    let i = app.active_tab;
    let doc = &mut app.tabs[i].scene.session.document;
    let mut rec = record::read(doc);
    rec.new_walls_layer = Some(layer.to_string());
    record::write(doc, &rec);
}

/// Le `LINE` del DWG `path` sul layer `layer` (senza badare alle maiuscole).
fn lines_on_layer(path: &Path, layer: &str) -> usize {
    crate::io::load_file(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .entities()
        .filter(|e| {
            matches!(e, EntityType::Line(_)) && e.common().layer.eq_ignore_ascii_case(layer)
        })
        .count()
}

/// Una polilinea chiusa per muro, tramezzo demolito: `AL_ESTRAI` scrive anche
/// lo stato di progetto e la riga di comando elenca le due giunzioni da
/// verificare. Il rilievo, il record e la storia degli annullamenti non cambiano.
#[test]
fn scripted_extract_writes_the_project_and_lists_the_junctions() {
    let tmp = TempDir::new("progetto");
    let mut app = fresh_app();
    load(&mut app, case_a(Form::ChiusaPerMuro, DrawingUnit::Metri), 6);
    run(&mut app, "AL_DEMOLISCI 4.05,0 4.05,3 N");
    assert_eq!(zones_in(doc(&app)).len(), 1, "storia: {}", history(&app));
    let before = rilievo_snapshot(&app);
    assert_eq!(before.len(), 5, "cinque polilinee chiuse");
    let steps = undo_steps(&app);
    let rec = record::read(doc(&app));
    forget_history(&mut app);

    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));

    let history = history(&app);
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    for path in &paths {
        assert!(path.is_file(), "{}: storia: {history}", path.display());
    }
    for at in [[4.05, 0.0], [4.05, 3.0]] {
        let junction = Notice::GiunzioneDaVerificare { at }.text();
        assert!(
            comes_after(&history, "AL_ESTRAI: scritti 3 file", &junction),
            "manca «{junction}»; storia: {history}"
        );
    }
    let progetto = crate::io::load_file(&paths[2]).unwrap();
    assert!(
        !progetto
            .entities()
            .any(|e| matches!(e, EntityType::Hatch(_))),
        "zone nel progetto"
    );
    // Sud, nord, ovest, est intere e le due teste rimaste del tramezzo.
    let polylines = progetto
        .entities()
        .filter(|e| matches!(e, EntityType::LwPolyline(_)))
        .count();
    assert_eq!(polylines, 6);
    assert_eq!(rilievo_snapshot(&app), before, "il rilievo non si tocca");
    assert_eq!(undo_steps(&app), steps);
    assert_eq!(record::read(doc(&app)), rec);
    assert_eq!(zones_in(doc(&app)).len(), 1);
}

/// La finestra propone il layer del record; senza record, il più frequente dei
/// muri; senza muri, nessuno.
#[test]
fn dialog_proposes_the_record_layer_then_the_walls_layer() {
    let (mut app, _, _) = app_with_two_zones();
    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(app.bim_extract.as_ref().unwrap().layer, LAYER_MURI);
    bim(&mut app, BimMsg::Cancel);

    remember_layer(&mut app, "TRAMEZZI");
    dispatch_line(&mut app, "AL_ESTRAI");
    assert_eq!(app.bim_extract.as_ref().unwrap().layer, "TRAMEZZI");
    bim(&mut app, BimMsg::Cancel);

    let mut empty = fresh_app();
    load(&mut empty, Vec::new(), 6);
    dispatch_line(&mut empty, "AL_ESTRAI");
    assert_eq!(empty.bim_extract.as_ref().unwrap().layer, "");
}

/// Da script, senza layer nel record e senza muri, i muri nuovi vanno sul
/// layer 0 e la riga di comando lo dice; nulla si ricorda nel disegno.
#[test]
fn script_without_walls_uses_layer_zero_and_says_so() {
    let tmp = TempDir::new("layer-zero");
    let mut app = fresh_app();
    load(&mut app, Vec::new(), 6);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));

    let history = history(&app);
    assert!(
        history.contains("i muri nuovi vanno sul layer 0"),
        "storia: {history}"
    );
    assert_eq!(dwg_count(tmp.path()), 3, "storia: {history}");
    assert_eq!(record::read(doc(&app)).new_walls_layer, None);
    assert_eq!(undo_steps(&app), steps);
}

/// Da script vale il layer ricordato nel record, anche se nel disegno non c'è:
/// le linee del muro nuovo stanno lì nel DWG di progetto.
#[test]
fn script_uses_the_remembered_layer() {
    let tmp = TempDir::new("layer-record");
    let (mut app, _, _) = app_with_two_zones();
    remember_layer(&mut app, "MURI-NUOVI");
    let steps = undo_steps(&app);

    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));

    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    assert!(paths[2].is_file(), "storia: {}", history(&app));
    // Il muro nuovo da 0,12 nel locale B: lati lunghi e teste sulle facce del
    // locale (le teste coincidono con i muri esistenti: giunzioni).
    assert_eq!(lines_on_layer(&paths[2], "MURI-NUOVI"), 2);
    assert_eq!(undo_steps(&app), steps);
    assert_eq!(
        record::read(doc(&app)).new_walls_layer.as_deref(),
        Some("MURI-NUOVI")
    );
}

/// Un layer scritto a mano che nel disegno non c'è si accetta: lo si crea nel
/// DWG di progetto con colore e tipo di linea del layer dei muri (R46), la riga
/// di comando lo dice e il record lo ricorda.
#[test]
fn dialog_accepts_a_new_layer_for_the_new_walls() {
    let tmp = TempDir::new("layer-scritto");
    let (mut app, _, _) = app_with_two_zones();
    {
        let i = app.active_tab;
        let muri = app.tabs[i]
            .scene
            .session
            .document
            .layers
            .get_mut(LAYER_MURI)
            .expect("layer dei muri nella tabella");
        muri.color = Color::from_index(3);
    }
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    bim(&mut app, BimMsg::Layer("  MURI-NUOVI ".to_string()));
    forget_history(&mut app);
    bim(&mut app, BimMsg::Ok);

    assert!(app.bim_extract.is_none(), "storia: {}", history(&app));
    let history = history(&app);
    assert!(
        history.contains(
            "il layer MURI-NUOVI dei muri nuovi non c'è nel disegno: creato nello stato di \
             progetto con colore, tipo di linea e spessore del layer MURI."
        ),
        "storia: {history}"
    );
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    assert_eq!(lines_on_layer(&paths[2], "MURI-NUOVI"), 2);
    let progetto = crate::io::load_file(&paths[2]).unwrap();
    let layer = progetto.layers.get("MURI-NUOVI").expect("layer nel DWG");
    assert_eq!(layer.color, Color::from_index(3));
    assert_eq!(
        record::read(doc(&app)).new_walls_layer.as_deref(),
        Some("MURI-NUOVI")
    );
    assert!(
        doc(&app).layers.get("MURI-NUOVI").is_none(),
        "non nel disegno"
    );
}

/// Con lo stato di progetto spuntato serve un layer valido per i muri nuovi:
/// vuoto, o con un carattere che AutoCAD non accetta, niente si scrive e la
/// finestra resta aperta. Senza progetto il layer non serve e non si ricorda.
#[test]
fn dialog_refuses_a_missing_or_invalid_layer_for_the_project() {
    let tmp = TempDir::new("layer-vuoto");
    let (mut app, _, _) = app_with_two_zones();
    let steps = undo_steps(&app);
    dispatch_line(&mut app, "AL_ESTRAI");
    pick_folder(&mut app, tmp.path());
    for (typed, error) in [
        ("   ", "AL_ESTRAI: indica il layer dei muri nuovi"),
        (
            "MURI/NUOVI",
            "AL_ESTRAI: «MURI/NUOVI» non è un nome di layer valido",
        ),
    ] {
        bim(&mut app, BimMsg::Layer(typed.to_string()));
        forget_history(&mut app);
        bim(&mut app, BimMsg::Ok);

        assert_eq!(
            app.active_modal,
            Some(ModalKind::BimExtract),
            "resta aperta"
        );
        assert!(
            history(&app).contains(error),
            "{typed:?}: storia: {}",
            history(&app)
        );
        assert!(
            history(&app).contains("Niente è stato scritto."),
            "storia: {}",
            history(&app)
        );
        assert_eq!(dwg_count(tmp.path()), 0);
    }

    bim(&mut app, BimMsg::Toggle(Elaborato::StatoDiProgetto));
    bim(&mut app, BimMsg::Ok);
    assert!(app.bim_extract.is_none(), "storia: {}", history(&app));
    assert_eq!(dwg_count(tmp.path()), 2);
    assert_eq!(record::read(doc(&app)).new_walls_layer, None);
    assert_eq!(undo_steps(&app), steps);
}

// ------------------------------------------------------- AL_LOCALE e AL_AGGIORNA

/// Le entità sul layer `layer`, con il loro handle, in ordine di handle.
fn on_layer(app: &OpenCADStudio, layer: &str) -> Vec<(Handle, EntityType)> {
    let mut entities: Vec<(Handle, EntityType)> = doc(app)
        .entities()
        .filter(|entity| entity.common().layer == layer)
        .map(|entity| (entity.common().handle, entity.clone()))
        .collect();
    entities.sort_by_key(|(handle, _)| handle.value());
    entities
}

/// Il contorno e il testo dell'unico locale di fatto (`AL-LOCALI`).
fn room_parts(app: &OpenCADStudio) -> ((Handle, EntityType), (Handle, EntityType)) {
    let parts = on_layer(app, LAYER_LOCALI);
    assert_eq!(parts.len(), 2, "contorno e testo: {parts:?}");
    let find = |is: fn(&EntityType) -> bool| {
        parts
            .iter()
            .find(|(_, entity)| is(entity))
            .cloned()
            .expect("parte del locale")
    };
    (
        find(|e| matches!(e, EntityType::LwPolyline(_))),
        find(|e| matches!(e, EntityType::MText(_))),
    )
}

fn polyline(entity: &EntityType) -> &LwPolyline {
    let EntityType::LwPolyline(polyline) = entity else {
        panic!("non è una LWPOLYLINE: {entity:?}")
    };
    polyline
}

fn mtext(entity: &EntityType) -> &MText {
    let EntityType::MText(text) = entity else {
        panic!("non è un MTEXT: {entity:?}")
    };
    text
}

/// L'area racchiusa dai vertici (lati dritti).
fn polyline_area(polyline: &LwPolyline) -> f64 {
    let v = &polyline.vertices;
    let twice: f64 = (0..v.len())
        .map(|k| {
            let (a, b) = (v[k].location, v[(k + 1) % v.len()].location);
            a.x * b.y - b.x * a.y
        })
        .sum();
    twice.abs() / 2.0
}

fn near(p: Vector3, q: [f64; 2]) -> bool {
    (p.x - q[0]).abs() < 1e-9 && (p.y - q[1]).abs() < 1e-9
}

/// L'handle della `LINE` del rilievo da `a` a `b`.
fn survey_line(app: &OpenCADStudio, a: [f64; 2], b: [f64; 2]) -> Handle {
    doc(app)
        .entities()
        .find(|e| matches!(e, EntityType::Line(l) if near(l.start, a) && near(l.end, b)))
        .map(|e| e.common().handle)
        .expect("linea del rilievo")
}

/// Il tramezzo del caso A (linee): la faccia di A passa da x = 4,00 a 3,90,
/// fuori dai comandi (come una modifica a mano del rilievo).
fn move_tramezzo_face(app: &mut OpenCADStudio) {
    let face = survey_line(app, [4.0, 0.0], [4.0, 3.0]);
    let i = app.active_tab;
    let Some(EntityType::Line(line)) = app.tabs[i].scene.session.document.get_entity_mut(face) else {
        panic!("faccia del tramezzo")
    };
    line.start.x = 3.9;
    line.end.x = 3.9;
}

#[test]
fn locale_fatto_writes_outline_and_label() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let before = rilievo_snapshot(&app);
    let steps = undo_steps(&app);

    run(&mut app, "AL_LOCALE 2,1.5 A");

    let history = history(&app);
    assert!(
        comes_after(
            &history,
            "AL_LOCALE (Fatto)  Punto interno del locale o [Fase]:",
            "Superficie netta 12,00 m². Nome del locale:"
        ),
        "storia: {history}"
    );
    assert!(
        comes_after(&history, "Superficie netta 12,00 m²", "Numero <nessuno>:"),
        "storia: {history}"
    );
    assert_eq!(active_command(&app), None);
    let ((_, outline), (_, text)) = room_parts(&app);
    let outline = polyline(&outline);
    assert!(outline.is_closed);
    assert_eq!(outline.vertices.len(), 4);
    assert!((polyline_area(outline) - 12.0).abs() < 1e-9);
    let text = mtext(&text);
    assert_eq!(text.value, "A\\PS = 12,00 m²");
    // Il documento nuovo ha TEXTSIZE 2,5, non plausibile in metri: 0,25 m
    // (fix finale, punto 6).
    assert_eq!(doc(&app).header.text_height, 2.5);
    assert_eq!(text.height, 0.25);
    assert!(near(text.insertion_point, [2.0, 1.5]));
    let room = Room {
        phase: Phase::Fatto,
        name: "A".into(),
        number: String::new(),
        seed: [2.0, 1.5],
        height: None,
    };
    let rooms = rooms_in(doc(&app));
    let parts: Vec<RoomPart> = rooms.iter().map(|(_, _, part)| *part).collect();
    assert_eq!(parts, [RoomPart::Contorno, RoomPart::Testo]);
    assert!(rooms.iter().all(|(_, r, _)| *r == room), "{rooms:?}");
    assert!(doc(&app).app_ids.contains(APP_LOCALE));
    assert!(on_layer(&app, LAYER_LOCALI_PROGETTO).is_empty());
    assert_eq!(rilievo_snapshot(&app), before, "il rilievo non si tocca");

    // Il locale è un passo di annullamento; i layer, la prima volta, un altro.
    assert_eq!(undo_steps(&app), steps + 2);
    undo(&mut app);
    assert!(on_layer(&app, LAYER_LOCALI).is_empty());
    assert!(!missing_layers(doc(&app)), "i layer restano");
    undo(&mut app);
    assert!(missing_layers(doc(&app)));
    assert_eq!(rilievo_snapshot(&app), before);
}

#[test]
fn locale_progetto_stores_only_the_seed() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let before = rilievo_snapshot(&app);

    run(&mut app, "AL_LOCALE F 3,1 Soggiorno");

    let history = history(&app);
    assert!(
        comes_after(
            &history,
            "AL_LOCALE (Progetto)  Punto interno del locale o [Fase]:",
            "Superficie netta 12,00 m². Nome del locale:"
        ),
        "storia: {history}"
    );
    assert!(
        on_layer(&app, LAYER_LOCALI).is_empty(),
        "né contorno né testo"
    );
    let seeds = on_layer(&app, LAYER_LOCALI_PROGETTO);
    assert_eq!(seeds.len(), 1, "storia: {history}");
    assert_eq!(mtext(&seeds[0].1).value, "Soggiorno");
    let room = Room {
        phase: Phase::Progetto,
        name: "Soggiorno".into(),
        number: String::new(),
        seed: [3.0, 1.0],
        height: None,
    };
    assert_eq!(
        rooms_in(doc(&app)),
        vec![(seeds[0].0, room, RoomPart::Seme)]
    );
    assert_eq!(rilievo_snapshot(&app), before);
}

#[test]
fn aggiorna_follows_the_survey() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let ((outline_handle, outline), (text_handle, _)) = room_parts(&app);
    move_tramezzo_face(&mut app);
    let survey = rilievo_snapshot(&app);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let log = history(&app);
    // R58: quale locale e da quanto a quanto, prima del riepilogo.
    assert!(
        comes_after(
            &log,
            "Locale A: 12,00 → 11,70 m².",
            "AL_AGGIORNA: 1 locali aggiornati."
        ),
        "storia: {log}"
    );
    let ((new_outline_handle, new_outline), (new_text_handle, text)) = room_parts(&app);
    assert_eq!(
        (new_outline_handle, new_text_handle),
        (outline_handle, text_handle),
        "stessi handle"
    );
    assert_eq!(mtext(&text).value, "A\\PS = 11,70 m²");
    let new_outline = polyline(&new_outline);
    assert!((polyline_area(new_outline) - 11.7).abs() < 1e-9);
    assert!(new_outline
        .vertices
        .iter()
        .any(|v| (v.location.x - 3.9).abs() < 1e-9));
    assert!(!new_outline
        .vertices
        .iter()
        .any(|v| (v.location.x - 4.0).abs() < 1e-9));
    assert_eq!(rilievo_snapshot(&app), survey, "il rilievo non si tocca");
    assert_eq!(undo_steps(&app), steps + 1, "un solo passo");

    // Niente da cambiare: nessun passo.
    forget_history(&mut app);
    run(&mut app, "AL_AGGIORNA");
    assert!(
        history(&app).contains("AL_AGGIORNA: 0 locali aggiornati."),
        "storia: {}",
        history(&app)
    );
    assert_eq!(undo_steps(&app), steps + 1);

    // Un annullamento riporta contorno e testo insieme.
    undo(&mut app);
    let ((_, old_outline), (_, old_text)) = room_parts(&app);
    assert_eq!(old_outline, outline);
    assert_eq!(mtext(&old_text).value, "A\\PS = 12,00 m²");
}

#[test]
fn aggiorna_reports_open_room() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let (outline, text) = room_parts(&app);
    let south = survey_line(&app, [0.0, 0.0], [4.0, 0.0]);
    let i = app.active_tab;
    app.tabs[i].scene.erase_entities(&[south]);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let history = history(&app);
    assert!(
        history.contains("Il locale A non è più chiuso: lasciato com'era."),
        "storia: {history}"
    );
    assert!(
        history.contains("AL_AGGIORNA: 0 locali aggiornati."),
        "storia: {history}"
    );
    assert_eq!(
        room_parts(&app),
        (outline, text),
        "polilinea e testo invariati"
    );
    assert_eq!(undo_steps(&app), steps, "nessun passo");
}

/// R67: il caso A con il locale A scritto da `AL_LOCALE`, contorno e testo
/// spostati a mano sul layer LOCALI, poi il rilievo corretto: il tramezzo
/// 0,20 m più a est, A da 12,00 a 12,60 m². Il lato est del contorno vecchio
/// (x = 4,00) ora cade dentro A. Gli handle di contorno e testo.
fn app_with_a_moved_room_outline() -> (OpenCADStudio, Handle, Handle) {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let ((outline, _), (text, _)) = room_parts(&app);
    let i = app.active_tab;
    let document = &mut app.tabs[i].scene.session.document;
    for handle in [outline, text] {
        move_to_layer(document, handle, "LOCALI");
    }
    shift_tramezzo(document, DrawingUnit::Metri, 0.2);
    forget_history(&mut app);
    (app, outline, text)
}

/// R67 in `AL_AGGIORNA` dall'app: il contorno spostato non fa da muro, A
/// passa a 12,60 m² sugli stessi handle (prima restava 12,00 e il comando
/// diceva «0 locali aggiornati»).
#[test]
fn aggiorna_ignores_a_moved_room_outline() {
    let (mut app, outline, text) = app_with_a_moved_room_outline();

    run(&mut app, "AL_AGGIORNA");

    let log = history(&app);
    assert!(
        comes_after(
            &log,
            "Locale A: 12,00 → 12,60 m².",
            "AL_AGGIORNA: 1 locali aggiornati."
        ),
        "storia: {log}"
    );
    let Some(EntityType::MText(label)) = doc(&app).get_entity(text) else {
        panic!("testo di A")
    };
    assert_eq!(label.value, "A\\PS = 12,60 m²");
    assert_eq!(label.common.layer, "LOCALI", "resta sul suo layer");
    let Some(EntityType::LwPolyline(contorno)) = doc(&app).get_entity(outline) else {
        panic!("contorno di A")
    };
    assert!((polyline_area(contorno) - 12.6).abs() < 1e-9);
}

/// R67 nei comandi delle zone (`zone_snapshot`): il lato est del contorno
/// vecchio non è un muro. Un muro nuovo lungo x = 4,00 nel locale A non dà
/// «nuovo su esistente», e il punto interno a x = 4,10 trova il locale A
/// intero (12,60 m²), non la striscia tra il contorno vecchio e la faccia
/// nuova (0,60 m²).
#[test]
fn zone_commands_ignore_a_moved_room_outline() {
    let (mut app, _, _) = app_with_a_moved_room_outline();

    run(&mut app, "AL_NUOVO 4,0 4,3 0.12");

    let log = history(&app);
    assert!(
        !log.contains(&Notice::NuovoSuEsistente.text()) && !log.contains("Confermi la zona?"),
        "storia: {log}"
    );
    assert_eq!(active_command(&app), None, "storia: {log}");
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {log}");
    assert_eq!(zones[0].zone.state, ZoneState::Nuovo);

    let (mut app, _, _) = app_with_a_moved_room_outline();

    run(&mut app, "AL_DEMOLISCI I 4.1,1.5 N");

    let log = history(&app);
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {log}");
    assert_eq!(zones[0].zone.state, ZoneState::Demolito);
    let outer = &zones[0].rings[0];
    let twice: f64 = (0..outer.len())
        .map(|k| {
            let (a, b) = (outer[k], outer[(k + 1) % outer.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    assert!(
        (twice.abs() / 2.0 - 12.6).abs() < 1e-9,
        "area {} invece di 12,60 m²; storia: {log}",
        twice.abs() / 2.0
    );
}

/// Review Focus 3, lato app: un vuoto di 2 mm all'angolo (0;0) di A, sulla
/// faccia ovest. Senza `HPGAPTOL` il locale non è chiuso; con 5 mm misura
/// 12,00, con l'avviso che lo chiude solo la tolleranza.
#[test]
fn gap_closed_by_hpgaptol() {
    let mut entities = case_a(Form::Continua, DrawingUnit::Metri);
    let west = entities
        .iter_mut()
        .find_map(|e| match e {
            EntityType::Line(l) if near(l.start, [0.0, 3.0]) && near(l.end, [0.0, 0.0]) => Some(l),
            _ => None,
        })
        .expect("faccia ovest di A");
    west.end = Vector3::new(0.0, 0.002, 0.0);
    let mut app = fresh_app();
    load(&mut app, entities, 6);
    let before = rilievo_snapshot(&app);

    run(&mut app, "AL_LOCALE 2,1.5 A");
    assert!(
        history(&app).contains(
            "Nessun locale chiuso attorno al punto (chiudi i vani con una linea di soglia o usa HPGAPTOL)."
        ),
        "storia: {}",
        history(&app)
    );
    assert!(on_layer(&app, LAYER_LOCALI).is_empty());
    assert_eq!(active_command(&app), None, "l'Invio finale chiude");

    dispatch_line(&mut app, "HPGAPTOL 0.005");
    forget_history(&mut app);
    run(&mut app, "AL_LOCALE 2,1.5 A");

    let log = history(&app);
    let tolerance = Notice::ChiusoPerTolleranza { name: "A".into() }.text();
    assert!(
        comes_after(&log, "Superficie netta 12,00 m²", &tolerance),
        "manca «{tolerance}»; storia: {log}"
    );
    let ((_, outline), (_, text)) = room_parts(&app);
    assert_eq!(mtext(&text).value, "A\\PS = 12,00 m²");
    let outline = polyline(&outline);
    assert!(outline.vertices.iter().all(|v| v.bulge == 0.0));
    // Since upstream v2026.43 the ring closes a 2 mm gap by joining the two
    // ends, so the outline loses the corner triangle (4 mm²).
    assert!((polyline_area(outline) - 12.0).abs() < 1e-2);

    // AL_AGGIORNA lo ritrova uguale e lo ridice.
    forget_history(&mut app);
    run(&mut app, "AL_AGGIORNA");
    let log = history(&app);
    assert!(
        log.contains("AL_AGGIORNA: 0 locali aggiornati."),
        "storia: {log}"
    );
    assert!(log.contains(&tolerance), "storia: {log}");
    assert_eq!(rilievo_snapshot(&app), before);
    dispatch_line(&mut app, "HPGAPTOL 0");
}

/// R54 e R55: il tramezzo (una polilinea chiusa per muro) si ferma 2 mm prima
/// del muro nord dopo che A e B sono stati scritti. La regione di A contiene il
/// seme di B: `AL_AGGIORNA` lo dice una volta sola e lascia i due locali
/// com'erano, senza passi di annullamento.
#[test]
fn aggiorna_reports_fused_rooms() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::ChiusaPerMuro, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    run(&mut app, "AL_LOCALE 6,1.5 B");
    let labels: Vec<String> = on_layer(&app, LAYER_LOCALI)
        .iter()
        .filter(|(_, e)| matches!(e, EntityType::MText(_)))
        .map(|(_, e)| mtext(e).value.clone())
        .collect();
    assert_eq!(labels, ["A\\PS = 12,00 m²", "B\\PS = 11,70 m²"]);
    let rooms_before = on_layer(&app, LAYER_LOCALI);
    let tramezzo = doc(&app)
        .entities()
        .find(|e| {
            matches!(e, EntityType::LwPolyline(p) if e.common().layer == LAYER_MURI
                && p.vertices.iter().any(|v| near(Vector3::new(v.location.x, v.location.y, 0.0), [4.1, 3.0])))
        })
        .map(|e| e.common().handle)
        .expect("tramezzo");
    let i = app.active_tab;
    if let Some(EntityType::LwPolyline(p)) = app.tabs[i].scene.session.document.get_entity_mut(tramezzo) {
        for v in &mut p.vertices {
            if (v.location.y - 3.0).abs() < 1e-9 {
                v.location.y = 2.998;
            }
        }
    }
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let history = history(&app);
    let fused = "Locali A + B fusi in uno (23,70 m²): nome da confermare.";
    assert_eq!(history.matches(fused).count(), 1, "storia: {history}");
    assert!(
        comes_after(&history, fused, "Locali A + B lasciati com'erano."),
        "storia: {history}"
    );
    assert!(
        history.contains("AL_AGGIORNA: 0 locali aggiornati."),
        "storia: {history}"
    );
    // Contorni e testi di A e B identici: 12,00 e 11,70 restano.
    assert_eq!(on_layer(&app, LAYER_LOCALI), rooms_before);
    assert_eq!(undo_steps(&app), steps, "nessun passo");
}

/// In un disegno in centimetri senza unità (INSUNITS = 0) e senza `TEXTSIZE`:
/// lo script risponde all'unità, la superficie esce in m² e il testo è alto
/// 0,25 m, detto in riga di comando.
#[test]
fn locale_asks_the_unit_and_falls_back_on_the_text_height() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Centimetri), 0);
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.text_height = 0.0;

    run(&mut app, "AL_LOCALE CM 200,150 A");

    let history = history(&app);
    assert!(
        history.contains(
            "AL_LOCALE: TEXTSIZE del disegno non è positiva: i testi dei locali sono alti 0,25 m."
        ),
        "storia: {history}"
    );
    let (_, (_, text)) = room_parts(&app);
    let text = mtext(&text);
    assert_eq!(text.value, "A\\PS = 12,00 m²");
    assert!((text.height - 25.0).abs() < 1e-9, "{}", text.height);
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Centimetri));
    assert_eq!(doc(&app).header.insertion_units, 0);
}

/// Fix finale, punto 6: un disegno in metri con `TEXTSIZE` 2,5 (nato da un
/// modello in millimetri come acadiso): il testo del locale è alto 0,25 m, non
/// 2,5 m, e la riga di comando dice perché.
#[test]
fn locale_in_metres_with_an_implausible_textsize_falls_back() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.text_height = 2.5;

    run(&mut app, "AL_LOCALE 2,1.5 A");

    let history = history(&app);
    assert!(
        history.contains(
            "AL_LOCALE: TEXTSIZE del disegno (2,50) è implausibile (oltre 1 m): i testi dei \
             locali sono alti 0,25 m."
        ),
        "storia: {history}"
    );
    let (_, (_, text)) = room_parts(&app);
    let text = mtext(&text);
    assert_eq!(text.value, "A\\PS = 12,00 m²");
    assert!((text.height - 0.25).abs() < 1e-12, "{}", text.height);
}

#[test]
fn aggiorna_skips_rooms_on_locked_layers() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let parts = room_parts(&app);
    move_tramezzo_face(&mut app);
    let i = app.active_tab;
    app.tabs[i]
        .scene
        .session
        .document
        .layers
        .get_mut(LAYER_LOCALI)
        .expect("layer dei locali")
        .lock();
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let history = history(&app);
    assert!(
        history.contains("AL_AGGIORNA: 0 locali aggiornati."),
        "storia: {history}"
    );
    assert!(
        history.contains("Locali su layer bloccati ignorati: 1."),
        "storia: {history}"
    );
    assert_eq!(room_parts(&app), parts);
    assert_eq!(undo_steps(&app), steps);
}

/// Un locale senza contorno (cancellato a mano): il testo si aggiorna e la
/// riga di comando dice che il contorno manca.
#[test]
fn aggiorna_updates_a_lone_text_and_says_so() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let ((outline, _), (text, _)) = room_parts(&app);
    let i = app.active_tab;
    app.tabs[i].scene.erase_entities(&[outline]);
    move_tramezzo_face(&mut app);
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let history = history(&app);
    assert!(
        history.contains("Locale A: c'è il testo ma non il contorno."),
        "storia: {history}"
    );
    // R60: l'area di prima viene dall'etichetta, anche senza contorno.
    assert!(
        history.contains("Locale A: 12,00 → 11,70 m²."),
        "storia: {history}"
    );
    assert!(
        history.contains("AL_AGGIORNA: 1 locali aggiornati."),
        "storia: {history}"
    );
    assert_eq!(mtext(&entity_of(&app, text)).value, "A\\PS = 11,70 m²");
    assert_eq!(
        on_layer(&app, LAYER_LOCALI).len(),
        1,
        "nessun contorno nuovo"
    );
}

/// R59: senza locali di fatto `AL_AGGIORNA` lo dice, senza chiedere l'unità
/// (INSUNITS = 0) e senza passi di annullamento. Un seme di progetto non è un
/// locale di fatto.
#[test]
fn aggiorna_without_rooms_says_so() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 0);
    let steps = undo_steps(&app);
    // Un rilancio lasciato a metà non vale più, come per le altre uscite.
    app.bim_pending = Some("AL_DEMOLISCI".into());

    run(&mut app, "AL_AGGIORNA");

    let log = history(&app);
    assert!(
        log.contains("AL_AGGIORNA: nessun locale di fatto nel disegno."),
        "storia: {log}"
    );
    assert!(!log.contains("Unità del disegno"), "storia: {log}");
    assert_eq!(active_command(&app), None);
    assert_eq!(app.bim_pending, None);
    assert_eq!(record::read(doc(&app)).unit, None);
    assert_eq!(undo_steps(&app), steps);

    // Con il solo seme di un locale di progetto è lo stesso.
    run(&mut app, "AL_UNITA M");
    run(&mut app, "AL_LOCALE F 3,1 Soggiorno");
    assert_eq!(on_layer(&app, LAYER_LOCALI_PROGETTO).len(), 1);
    forget_history(&mut app);
    run(&mut app, "AL_AGGIORNA");
    assert!(
        history(&app).contains("AL_AGGIORNA: nessun locale di fatto nel disegno."),
        "storia: {}",
        history(&app)
    );
}

/// R59: con `HPGAPTOL` a 5 mm, un tramezzo spostato di 4 mm cambia l'etichetta
/// e anche il contorno (confrontato alla tolleranza di base).
#[test]
fn aggiorna_with_hpgaptol_moves_the_outline_too() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::ChiusaPerMuro, DrawingUnit::Metri), 6);
    dispatch_line(&mut app, "HPGAPTOL 0.005");
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let ((outline_handle, _), (text_handle, _)) = room_parts(&app);
    let tramezzo = doc(&app)
        .entities()
        .find(|e| {
            matches!(e, EntityType::LwPolyline(p) if e.common().layer == LAYER_MURI
                && p.vertices.iter().any(|v| near(Vector3::new(v.location.x, v.location.y, 0.0), [4.1, 3.0])))
        })
        .map(|e| e.common().handle)
        .expect("tramezzo");
    let i = app.active_tab;
    if let Some(EntityType::LwPolyline(p)) = app.tabs[i].scene.session.document.get_entity_mut(tramezzo) {
        for v in &mut p.vertices {
            v.location.x += 0.004;
        }
    }
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let history = history(&app);
    assert!(
        history.contains("Locale A: 12,00 → 12,01 m²."),
        "storia: {history}"
    );
    let ((outline, new_outline), (text, new_text)) = room_parts(&app);
    assert_eq!((outline, text), (outline_handle, text_handle));
    assert_eq!(mtext(&new_text).value, "A\\PS = 12,01 m²");
    assert!(
        polyline(&new_outline)
            .vertices
            .iter()
            .any(|v| (v.location.x - 4.004).abs() < 1e-9),
        "il contorno segue il tramezzo"
    );
    dispatch_line(&mut app, "HPGAPTOL 0");
}

/// R59: un locale con una parete ad arco (mezzo disco sopra un rettangolo
/// 2 × 1). Il contorno porta l'arco vero; rimisurato uguale non cambia (nessun
/// passo); con la parete sud spostata l'arco resta e l'area di prima tiene
/// conto dell'arco.
#[test]
fn aggiorna_keeps_true_arcs() {
    let wall = |a: [f64; 2], b: [f64; 2]| {
        let mut line =
            Line::from_points(Vector3::new(a[0], a[1], 0.0), Vector3::new(b[0], b[1], 0.0));
        line.common.layer = LAYER_MURI.to_string();
        EntityType::Line(line)
    };
    let mut arc = Arc::from_center_radius_angles(Vector3::ZERO, 1.0, 0.0, std::f64::consts::PI);
    arc.common.layer = LAYER_MURI.to_string();
    let entities = vec![
        wall([-1.0, -1.0], [1.0, -1.0]),
        wall([1.0, -1.0], [1.0, 0.0]),
        EntityType::Arc(arc),
        wall([-1.0, 0.0], [-1.0, -1.0]),
    ];
    let mut app = fresh_app();
    load(&mut app, entities, 6);
    run(&mut app, "AL_LOCALE 0,-0.5 Abside");
    let ((_, outline), (_, text)) = room_parts(&app);
    // 2 × 1 + π/2 = 3,5708.
    assert_eq!(mtext(&text).value, "Abside\\PS = 3,57 m²");
    let has_arc = |entity: &EntityType| {
        polyline(entity)
            .vertices
            .iter()
            .any(|v| v.bulge.abs() > 1e-6)
    };
    assert!(has_arc(&outline), "arco vero nel contorno");

    let steps = undo_steps(&app);
    forget_history(&mut app);
    run(&mut app, "AL_AGGIORNA");
    assert!(
        history(&app).contains("AL_AGGIORNA: 0 locali aggiornati."),
        "storia: {}",
        history(&app)
    );
    assert_eq!(undo_steps(&app), steps, "nessun passo");
    assert_eq!(room_parts(&app).0 .1, outline);

    // La parete sud da y = -1 a y = -0,9: 1,8 + π/2 = 3,3708.
    let south = survey_line(&app, [-1.0, -1.0], [1.0, -1.0]);
    let i = app.active_tab;
    if let Some(EntityType::Line(line)) = app.tabs[i].scene.session.document.get_entity_mut(south) {
        line.start.y = -0.9;
        line.end.y = -0.9;
    }
    forget_history(&mut app);
    run(&mut app, "AL_AGGIORNA");
    let history = history(&app);
    assert!(
        history.contains("Locale Abside: 3,57 → 3,37 m²."),
        "storia: {history}"
    );
    let ((_, new_outline), (_, new_text)) = room_parts(&app);
    assert_eq!(mtext(&new_text).value, "Abside\\PS = 3,37 m²");
    assert!(has_arc(&new_outline), "l'arco resta");
    assert_eq!(undo_steps(&app), steps + 1);
}

/// R60: con il pilastro l'etichetta dice l'area netta (11,91). Spento il layer
/// del pilastro, la riga dice da quanto a quanto: 11,91 → 12,00, non 12,00 →
/// 12,00 (il contorno, solo l'anello esterno, è lordo).
#[test]
fn aggiorna_reports_the_net_area_with_a_pillar() {
    let mut entities = case_a(Form::Continua, DrawingUnit::Metri);
    entities.push(crate::bim::fixtures::pilastro(DrawingUnit::Metri));
    let mut app = fresh_app();
    load(&mut app, entities, 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let ((_, outline), (_, text)) = room_parts(&app);
    assert_eq!(mtext(&text).value, "A\\PS = 11,91 m²");
    let i = app.active_tab;
    app.tabs[i]
        .scene
        .session
        .document
        .layers
        .get_mut(crate::bim::fixtures::LAYER_PILASTRI)
        .expect("layer del pilastro")
        .turn_off();
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let history = history(&app);
    assert!(
        comes_after(
            &history,
            "Locale A: 11,91 → 12,00 m².",
            "AL_AGGIORNA: 1 locali aggiornati."
        ),
        "storia: {history}"
    );
    let ((_, new_outline), (_, new_text)) = room_parts(&app);
    assert_eq!(mtext(&new_text).value, "A\\PS = 12,00 m²");
    assert_eq!(new_outline, outline, "l'anello esterno è lo stesso");
}

/// R55 e R59 con un locale scritto «da confermare»: B nasce dentro la regione
/// unita da un vuoto (il seme di A ci sta dentro); finché il vuoto c'è,
/// `AL_AGGIORNA` lascia com'erano A e B; chiuso il vuoto, B torna 11,70 e
/// perde la nota, A resta com'era.
#[test]
fn aggiorna_drops_the_note_when_the_gap_closes() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::ChiusaPerMuro, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let tramezzo = doc(&app)
        .entities()
        .find(|e| {
            matches!(e, EntityType::LwPolyline(p) if e.common().layer == LAYER_MURI
                && p.vertices.iter().any(|v| near(Vector3::new(v.location.x, v.location.y, 0.0), [4.1, 3.0])))
        })
        .map(|e| e.common().handle)
        .expect("tramezzo");
    let set_top = |app: &mut OpenCADStudio, from: f64, to: f64| {
        let i = app.active_tab;
        if let Some(EntityType::LwPolyline(p)) = app.tabs[i].scene.session.document.get_entity_mut(tramezzo)
        {
            for v in &mut p.vertices {
                if (v.location.y - from).abs() < 1e-9 {
                    v.location.y = to;
                }
            }
        }
    };
    set_top(&mut app, 3.0, 2.998);
    run(&mut app, "AL_LOCALE 6,1.5 B");
    let label_of = |app: &OpenCADStudio, name: &str| {
        on_layer(app, LAYER_LOCALI)
            .iter()
            .filter_map(|(_, e)| match e {
                EntityType::MText(t) if t.value.starts_with(name) => Some(t.value.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(label_of(&app, "B"), ["B (da confermare)\\PS = 23,70 m²"]);
    let rooms_before = on_layer(&app, LAYER_LOCALI);
    forget_history(&mut app);

    run(&mut app, "AL_AGGIORNA");

    let fused = history(&app);
    assert!(
        fused.contains("Locali A + B lasciati com'erano."),
        "storia: {fused}"
    );
    assert_eq!(on_layer(&app, LAYER_LOCALI), rooms_before, "niente cambia");

    // Il vuoto si chiude.
    set_top(&mut app, 2.998, 3.0);
    forget_history(&mut app);
    run(&mut app, "AL_AGGIORNA");

    let closed = history(&app);
    assert!(
        comes_after(
            &closed,
            "Locale B: 23,70 → 11,70 m².",
            "AL_AGGIORNA: 1 locali aggiornati."
        ),
        "storia: {closed}"
    );
    assert_eq!(label_of(&app, "B"), ["B\\PS = 11,70 m²"]);
    assert_eq!(label_of(&app, "A"), ["A\\PS = 12,00 m²"]);
}

// ------------------------------------------------- Locali negli elaborati

/// I testi (`MTEXT`) sul layer `layer` di un documento, in ordine alfabetico.
fn labels_in(doc: &Document, layer: &str) -> Vec<String> {
    let mut labels: Vec<String> = doc
        .entities()
        .filter(|e| e.common().layer.eq_ignore_ascii_case(layer))
        .filter_map(|e| match e {
            EntityType::MText(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect();
    labels.sort();
    labels
}

/// Le polilinee del rilievo (layer `MURI`) di `doc` sono quelle di `survey`:
/// stesse in numero, e per ognuna una con la stessa chiusura e gli stessi
/// vertici (entro 1e-6) e bulge.
#[track_caller]
fn same_survey_polylines(doc: &Document, survey: &[(Handle, EntityType)], what: &str) {
    let found: Vec<&LwPolyline> = doc
        .entities()
        .filter_map(|e| match e {
            EntityType::LwPolyline(p) if p.common.layer == LAYER_MURI => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), survey.len(), "{what}");
    for (_, entity) in survey {
        let original = polyline(entity);
        let same = |p: &&LwPolyline| {
            p.is_closed == original.is_closed
                && p.vertices.len() == original.vertices.len()
                && p.vertices.iter().zip(&original.vertices).all(|(a, b)| {
                    (a.location.x - b.location.x).abs() <= 1e-6
                        && (a.location.y - b.location.y).abs() <= 1e-6
                        && (a.bulge - b.bulge).abs() <= 1e-9
                })
        };
        assert!(
            found.iter().any(same),
            "{what}: manca la polilinea {:?}",
            original.vertices
        );
    }
}

/// Spec §7, «Originali intatti», per tutto il giro: caso A a polilinee, un
/// varco nel tramezzo (`AL_DEMOLISCI`, poi `AL_STATO V`), un muro nuovo in B,
/// i locali di fatto A e B, un locale di progetto, `AL_AGGIORNA` e
/// `AL_ESTRAI`. Dopo ogni comando le entità del rilievo hanno lo stesso
/// handle, la stessa geometria e gli stessi attributi; i tre DWG si rileggono,
/// nel fatto e nella comparativa il rilievo è lo stesso al micron, nel
/// progetto ci sono i locali ricalcolati.
#[test]
fn full_flow_never_touches_the_survey() {
    let tmp = TempDir::new("giro-completo");
    let mut app = fresh_app();
    load(&mut app, case_a(Form::ChiusaPerMuro, DrawingUnit::Metri), 6);
    let before = rilievo_snapshot(&app);
    assert_eq!(before.len(), 5, "cinque polilinee chiuse");
    let step = |app: &mut OpenCADStudio, cmd: &str| {
        run(app, cmd);
        assert_eq!(active_command(app), None, "{cmd}: storia: {}", history(app));
        assert_eq!(
            rilievo_snapshot(app),
            before,
            "{cmd}: il rilievo è cambiato; storia: {}",
            history(app)
        );
    };

    step(&mut app, "AL_DEMOLISCI 4.05,1 4.05,1.9 N");
    step(&mut app, "AL_NUOVO 6,0 6,3 0.12");
    let demolita = zones_in(doc(&app))
        .iter()
        .find(|z| z.zone.state == ZoneState::Demolito)
        .map(|z| z.handle)
        .expect("zona demolita");
    select(&mut app, &[demolita]);
    step(&mut app, "AL_STATO V");
    assert!(zone_of(&app, demolita).varco, "storia: {}", history(&app));
    select(&mut app, &[]);
    step(&mut app, "AL_LOCALE 2,1.5 A");
    step(&mut app, "AL_LOCALE 7,1.5 B");
    step(&mut app, "AL_LOCALE F 5,1.5 Studio");
    assert!(
        history(&app).contains("Superficie netta 5,52 m²"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(
        labels_in(doc(&app), LAYER_LOCALI),
        ["A\\PS = 12,00 m²", "B\\PS = 11,70 m²"]
    );
    forget_history(&mut app);
    step(&mut app, "AL_AGGIORNA");
    assert!(
        history(&app).contains("AL_AGGIORNA: 0 locali aggiornati."),
        "storia: {}",
        history(&app)
    );
    let rooms = on_layer(&app, LAYER_LOCALI);
    let seeds = on_layer(&app, LAYER_LOCALI_PROGETTO);
    let steps = undo_steps(&app);
    forget_history(&mut app);
    step(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));

    let log = history(&app);
    assert!(
        log.contains(&format!(
            "AL_ESTRAI: scritti 3 file in {}.",
            tmp.path().display()
        )),
        "storia: {log}"
    );
    assert!(
        log.contains(&Notice::Varco { area_m2: 0.09 }.text()),
        "storia: {log}"
    );
    // L'estrazione non tocca né i locali né la storia degli annullamenti.
    assert_eq!(on_layer(&app, LAYER_LOCALI), rooms);
    assert_eq!(on_layer(&app, LAYER_LOCALI_PROGETTO), seeds);
    assert_eq!(undo_steps(&app), steps);

    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    let loaded: Vec<Document> = paths
        .iter()
        .map(|path| {
            assert!(path.is_file(), "{}: storia: {log}", path.display());
            crate::io::load_file(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        })
        .collect();
    let (fatto, comparativa, progetto) = (&loaded[0], &loaded[1], &loaded[2]);
    same_survey_polylines(fatto, &before, "stato di fatto");
    same_survey_polylines(comparativa, &before, "demolizioni e costruzioni");
    assert_eq!(
        labels_in(fatto, LAYER_LOCALI),
        ["A\\PS = 12,00 m²", "B\\PS = 11,70 m²"]
    );
    assert!(labels_in(comparativa, LAYER_LOCALI).is_empty());
    assert_eq!(
        comparativa
            .entities()
            .filter(|e| matches!(e, EntityType::Hatch(_)))
            .count(),
        2,
        "le due zone"
    );
    // Progetto: A resta (il varco non lo unisce), B diviso dal muro nuovo,
    // la parte senza seme di fatto prende il nome del seme di progetto.
    assert_eq!(
        labels_in(progetto, LAYER_LOCALI),
        [
            "A\\PS = 12,00 m²",
            "B\\PS = 5,82 m²",
            "Studio\\PS = 5,52 m²"
        ]
    );
    assert!(labels_in(progetto, LAYER_LOCALI_PROGETTO).is_empty());
    for (path, out) in paths.iter().zip(&loaded) {
        assert!(
            !out.app_ids.iter().any(|a| a.name.starts_with("ARCHLINE")),
            "{}: APPID nostro",
            path.display()
        );
        assert!(
            out.entities().all(|e| e
                .common()
                .extended_data
                .records()
                .iter()
                .all(|r| !r.application_name.starts_with("ARCHLINE"))),
            "{}: XDATA nostro",
            path.display()
        );
    }
}

/// R61, lato app: `AL_ESTRAI` misura i locali con `HPGAPTOL`, come
/// `AL_LOCALE` e `AL_AGGIORNA`. Un vuoto di 2 mm all'angolo di A, A scritto
/// con HPGAPTOL 5 mm, poi la faccia del tramezzo spostata a mano: l'estratto
/// dice 11,70 (fatto e progetto), con le righe dell'etichetta vecchia e della
/// tolleranza; il disegno di lavoro resta a 12,00. Con HPGAPTOL 0 A non è
/// chiuso e resta com'era.
#[test]
fn extract_measures_rooms_with_hpgaptol() {
    let mut entities = case_a(Form::Continua, DrawingUnit::Metri);
    let west = entities
        .iter_mut()
        .find_map(|e| match e {
            EntityType::Line(l) if near(l.start, [0.0, 3.0]) && near(l.end, [0.0, 0.0]) => Some(l),
            _ => None,
        })
        .expect("faccia ovest di A");
    west.end = Vector3::new(0.0, 0.002, 0.0);
    let mut app = fresh_app();
    load(&mut app, entities, 6);
    dispatch_line(&mut app, "HPGAPTOL 0.005");
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let (_, (text, _)) = room_parts(&app);
    assert_eq!(mtext(&entity_of(&app, text)).value, "A\\PS = 12,00 m²");
    move_tramezzo_face(&mut app);
    let survey = rilievo_snapshot(&app);
    let tmp = TempDir::new("hpgaptol");
    forget_history(&mut app);

    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));

    let log = history(&app);
    let stale = "Locale A: etichetta nel disegno 12,00 → 11,70 m² nell'estratto.";
    assert!(
        comes_after(&log, "AL_ESTRAI: scritti 3 file", stale),
        "storia: {log}"
    );
    let tolerance = Notice::ChiusoPerTolleranza { name: "A".into() }.text();
    assert_eq!(log.matches(&tolerance).count(), 1, "storia: {log}");
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    let load_dwg = |path: &Path| crate::io::load_file(path).unwrap();
    assert_eq!(
        labels_in(&load_dwg(&paths[0]), LAYER_LOCALI),
        ["A\\PS = 11,70 m²"]
    );
    assert_eq!(
        labels_in(&load_dwg(&paths[2]), LAYER_LOCALI),
        ["A\\PS = 11,70 m²"]
    );
    assert_eq!(mtext(&entity_of(&app, text)).value, "A\\PS = 12,00 m²");
    assert_eq!(rilievo_snapshot(&app), survey);

    dispatch_line(&mut app, "HPGAPTOL 0");
    let tmp = TempDir::new("senza-hpgaptol");
    forget_history(&mut app);
    run(&mut app, &format!("AL_ESTRAI {}", tmp.path().display()));
    let log = history(&app);
    assert!(
        log.contains("Il locale A non è più chiuso: lasciato com'era."),
        "storia: {log}"
    );
    assert!(!log.contains(stale), "storia: {log}");
    let paths = extracted_paths(tmp.path(), &tab_title(&app));
    assert_eq!(
        labels_in(&load_dwg(&paths[0]), LAYER_LOCALI),
        ["A\\PS = 12,00 m²"]
    );
}

// -------------------------------------------------------------- AL_ALTEZZA

/// Spec parte 2, §5.1: `AL_ALTEZZA L` scrive la predefinita del livello nel
/// record, in un passo di annullamento a sé, e ripete l'altezza in metri.
#[test]
fn altezza_livello_saves_default_and_echoes_metres() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let before = rilievo_snapshot(&app);
    let steps = undo_steps(&app);

    run(&mut app, "AL_ALTEZZA L 2.70");

    assert_eq!(
        record::read(doc(&app)).default_height,
        Some(2.7),
        "storia: {}",
        history(&app)
    );
    assert!(
        history(&app).contains("altezza 2,70 m"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(undo_steps(&app), steps + 1, "un passo di annullamento");
    assert_eq!(active_command(&app), None);
    assert_eq!(doc(&app).header.insertion_units, 6);
    assert_eq!(rilievo_snapshot(&app), before, "il rilievo non si tocca");

    // Lo stesso valore di nuovo: nessun passo vuoto.
    run(&mut app, "AL_ALTEZZA L 2.70");
    assert_eq!(undo_steps(&app), steps + 1);

    undo(&mut app);
    assert_eq!(record::read(doc(&app)).default_height, None);

    // Riga intera data a `dispatch_command`: la virgola decimale arriva intera.
    dispatch_line(&mut app, "AL_ALTEZZA L 3,20");
    assert_eq!(record::read(doc(&app)).default_height, Some(3.2));
    assert!(
        history(&app).contains("altezza 3,20 m"),
        "storia: {}",
        history(&app)
    );
}

/// Caso J (spec parte 2, §3 e §7): l'altezza si digita in unità del disegno.
/// In centimetri «270» è 2,70 m; «2.7» è 2,7 cm, con l'avviso di intervallo e
/// il valore scritto lo stesso (un avviso, non un blocco).
#[test]
fn altezza_livello_in_cm_echoes_and_warns() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Centimetri), 5);
    let warning = "fuori dall'intervallo 0,50–10 m";

    run(&mut app, "AL_ALTEZZA L 270");
    let log = history(&app);
    assert_eq!(
        record::read(doc(&app)).default_height,
        Some(270.0),
        "storia: {log}"
    );
    assert!(log.contains("altezza 270 cm = 2,70 m"), "storia: {log}");
    assert!(!log.contains(warning), "storia: {log}");

    forget_history(&mut app);
    run(&mut app, "AL_ALTEZZA L 2.7");
    let log = history(&app);
    assert!(log.contains("altezza 2,7 cm = 0,03 m"), "storia: {log}");
    assert!(
        log.contains(&Notice::AltezzaFuoriIntervallo { value_m: 0.027 }.text()),
        "storia: {log}"
    );
    assert_eq!(record::read(doc(&app)).default_height, Some(2.7));
    assert_eq!(doc(&app).header.insertion_units, 5, "INSUNITS non si scrive");

    // Dalla riga di comando, come la scrive Mauro: il prompt dice l'unità e
    // «275,5» va al comando prima che il runner lo prenda per un punto.
    run(&mut app, "AL_ALTEZZA");
    answer(&mut app, "L");
    assert!(
        history(&app).contains("Altezza predefinita del livello (cm):"),
        "storia: {}",
        history(&app)
    );
    let _ = app.update(Message::CommandInput("275,5".to_string()));
    let task = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Submit));
    app.drive_headless_task(task).expect("nessun dialogo");
    let i = app.active_tab;
    app.finish_pending_history(i);
    assert_eq!(
        record::read(doc(&app)).default_height,
        Some(275.5),
        "storia: {}",
        history(&app)
    );
    assert!(
        history(&app).contains("altezza 275,5 cm = "),
        "storia: {}",
        history(&app)
    );
    assert_eq!(active_command(&app), None);
}

/// `AL_ALTEZZA S` scrive l'altezza su zone e locali selezionati in un solo
/// passo di annullamento: di un locale di fatto basta una parte, contorno e
/// testo cambiano insieme. `AL_ALTEZZA R` la toglie. Solo l'XDATA cambia: il
/// rilievo, la geometria e il testo dei locali restano.
#[test]
fn altezza_selection_writes_zones_and_rooms_in_one_step() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_DEMOLISCI 4.05,0 4.05,3 N");
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {}", history(&app));
    let zone = zones[0].handle;
    let ((outline, _), (text, _)) = room_parts(&app);
    let before = rilievo_snapshot(&app);
    let zone_before = entity_of(&app, zone);
    let outline_before = entity_of(&app, outline);
    let text_before = entity_of(&app, text);
    let room_heights = |app: &OpenCADStudio| -> Vec<(RoomPart, Option<f64>)> {
        rooms_in(doc(app))
            .into_iter()
            .map(|(_, room, part)| (part, room.height))
            .collect()
    };

    // Senza selezione: un errore e nessun passo.
    select(&mut app, &[]);
    let steps = undo_steps(&app);
    dispatch_line(&mut app, "AL_ALTEZZA S 3");
    assert_eq!(
        app.command_line.last_error.as_deref(),
        Some("AL_ALTEZZA: nessun oggetto selezionato.")
    );
    assert_eq!(undo_steps(&app), steps);

    // La zona e il solo contorno del locale.
    select(&mut app, &[zone, outline]);
    forget_history(&mut app);
    run(&mut app, "AL_ALTEZZA S 3.00");

    assert_eq!(
        zone_of(&app, zone).height,
        Some(3.0),
        "storia: {}",
        history(&app)
    );
    assert_eq!(
        room_heights(&app),
        [
            (RoomPart::Contorno, Some(3.0)),
            (RoomPart::Testo, Some(3.0))
        ]
    );
    assert!(
        history(&app).contains("1 zone e 1 locali"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(undo_steps(&app), steps + 1, "un solo passo");
    assert_eq!(rilievo_snapshot(&app), before, "il rilievo non si tocca");
    let hatch = entity_of(&app, zone);
    assert_eq!(hatch.common().layer, LAYER_DEMOLIZIONI);
    assert_eq!(hatch.common().color, Color::from_index(ACI_GIALLO));
    assert_eq!(mtext(&entity_of(&app, text)).value, "A\\PS = 12,00 m²");
    assert_eq!(
        polyline(&entity_of(&app, outline)).vertices,
        polyline(&outline_before).vertices
    );

    // Un annullamento riporta tutto com'era.
    undo(&mut app);
    assert_eq!(entity_of(&app, zone), zone_before);
    assert_eq!(entity_of(&app, outline), outline_before);
    assert_eq!(entity_of(&app, text), text_before);

    // Di nuovo, poi `R` dal solo testo: tutto torna senza altezza.
    select(&mut app, &[zone, outline]);
    run(&mut app, "AL_ALTEZZA S 3.00");
    select(&mut app, &[zone, text]);
    let steps = undo_steps(&app);
    run(&mut app, "AL_ALTEZZA R");
    assert_eq!(zone_of(&app, zone).height, None, "storia: {}", history(&app));
    assert_eq!(
        room_heights(&app),
        [(RoomPart::Contorno, None), (RoomPart::Testo, None)]
    );
    assert_eq!(undo_steps(&app), steps + 1, "un solo passo");
    assert_eq!(rilievo_snapshot(&app), before);

    // Niente da togliere: nessun passo.
    run(&mut app, "AL_ALTEZZA R");
    assert_eq!(undo_steps(&app), steps + 1);
}

/// Dal pulsante della barra (`AL_ALTEZZA` da solo): scelti `S` o `R` senza
/// nulla di selezionato, la selezione mancante si dice subito, prima di
/// chiedere il valore, e il comando finisce senza passi. Con una selezione
/// `S` chiede il valore e lo scrive come la riga intera.
#[test]
fn altezza_from_the_button_reports_the_empty_selection_at_once() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_DEMOLISCI 4.05,0 4.05,3 N");
    let zones = zones_in(doc(&app));
    assert_eq!(zones.len(), 1, "storia: {}", history(&app));
    let zone = zones[0].handle;
    let steps = undo_steps(&app);

    for keyword in ["S", "R"] {
        select(&mut app, &[]);
        forget_history(&mut app);
        run(&mut app, "AL_ALTEZZA");
        assert_eq!(active_command(&app), Some("AL_ALTEZZA"));
        let revision = app.command_line.error_revision;
        answer(&mut app, keyword);
        assert_ne!(
            app.command_line.error_revision,
            revision,
            "{keyword}: un errore subito, storia: {}",
            history(&app)
        );
        assert_eq!(
            app.command_line.last_error.as_deref(),
            Some("AL_ALTEZZA: nessun oggetto selezionato."),
            "{keyword}"
        );
        assert!(
            !history(&app).contains("Altezza (m):"),
            "{keyword}: il valore non si chiede, storia: {}",
            history(&app)
        );
        assert_eq!(active_command(&app), None, "{keyword}: nessuna domanda");
        assert_eq!(undo_steps(&app), steps, "{keyword}: nessun passo");
        assert_eq!(zone_of(&app, zone).height, None);
    }

    // Con la zona selezionata `S` chiede il valore, poi lo scrive.
    select(&mut app, &[zone]);
    forget_history(&mut app);
    run(&mut app, "AL_ALTEZZA");
    answer(&mut app, "S");
    assert!(
        history(&app).contains("Altezza (m):"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(active_command(&app), Some("AL_ALTEZZA"));
    answer(&mut app, "3");
    let i = app.active_tab;
    app.finish_pending_history(i);
    assert_eq!(
        zone_of(&app, zone).height,
        Some(3.0),
        "storia: {}",
        history(&app)
    );
    assert_eq!(undo_steps(&app), steps + 1, "un solo passo");
    assert_eq!(active_command(&app), None);
}

/// Valori ≤ 0, non numerici o con argomenti in più: un errore, il record e i
/// passi di annullamento restano com'erano.
#[test]
fn altezza_rejects_bad_values() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_ALTEZZA L 2.70");
    let rec = record::read(doc(&app));
    assert_eq!(rec.default_height, Some(2.7), "storia: {}", history(&app));
    let steps = undo_steps(&app);

    for line in [
        "AL_ALTEZZA L -1",
        "AL_ALTEZZA L abc",
        "AL_ALTEZZA L 0",
        "AL_ALTEZZA L 1 2",
        "AL_ALTEZZA L NaN",
        "AL_ALTEZZA L inf",
        "AL_ALTEZZA L",
        "AL_ALTEZZA S",
        "AL_ALTEZZA S 0,0",
        "AL_ALTEZZA R 2",
        "AL_ALTEZZA X",
    ] {
        forget_history(&mut app);
        let revision = app.command_line.error_revision;
        dispatch_line(&mut app, line);
        assert_ne!(
            app.command_line.error_revision,
            revision,
            "{line}: un messaggio d'errore, storia: {}",
            history(&app)
        );
        assert!(
            app.command_line
                .last_error
                .as_deref()
                .is_some_and(|e| e.starts_with("AL_ALTEZZA:")),
            "{line}: {:?}",
            app.command_line.last_error
        );
        assert_eq!(record::read(doc(&app)), rec, "{line}: record invariato");
        assert_eq!(undo_steps(&app), steps, "{line}: nessun passo");
        assert_eq!(active_command(&app), None, "{line}: nessuna domanda");
    }

    // Anche dal prompt, come da script.
    forget_history(&mut app);
    run(&mut app, "AL_ALTEZZA L abc");
    assert!(
        history(&app).contains("AL_ALTEZZA: valore non valido"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(record::read(doc(&app)), rec);
    assert_eq!(undo_steps(&app), steps);
}

/// Come per `AL_UNITA` (`unit_record_that_cannot_be_written_leaves_no_undo_step`):
/// un disegno senza dizionario radice non tiene il record, e `AL_ALTEZZA L`
/// lo dice senza lasciare un passo vuoto né segnare il disegno come modificato.
#[test]
fn altezza_record_that_cannot_be_written_leaves_no_undo_step() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.named_objects_dict_handle = Handle::NULL;
    app.tabs[i].dirty = false;
    let steps = undo_steps(&app);

    dispatch_line(&mut app, "AL_ALTEZZA L 2.70");

    assert_eq!(
        app.command_line.last_error.as_deref(),
        Some("AL_ALTEZZA: impossibile salvare l'altezza nel disegno.")
    );
    assert_eq!(record::read(doc(&app)).default_height, None);
    assert_eq!(undo_steps(&app), steps, "nessun passo vuoto");
    assert!(!app.tabs[i].dirty, "il disegno non è cambiato");
}

/// Con `INSUNITS` = 0 e nessun record l'altezza non si legge in unità
/// presunte: `AL_ALTEZZA` chiede l'unità e riparte (come `AL_DEMOLISCI` in
/// `unit_is_asked_and_insunits_untouched`); `INSUNITS` non si scrive mai.
#[test]
fn altezza_asks_the_unit_when_insunits_is_zero() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Centimetri), 0);

    run(&mut app, "AL_ALTEZZA");
    assert_eq!(active_command(&app), Some("AL_UNITA"));
    assert!(
        history(&app).contains(
            "Unità del disegno non specificata (INSUNITS = 0). [Millimetri/Centimetri/Metri]:"
        ),
        "storia: {}",
        history(&app)
    );
    assert_eq!(record::read(doc(&app)), record::ProjectRecord::default());

    answer(&mut app, "CM");
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Centimetri));
    assert_eq!(
        doc(&app).header.insertion_units,
        0,
        "INSUNITS non si scrive mai"
    );
    assert_eq!(
        active_command(&app),
        Some("AL_ALTEZZA"),
        "AL_ALTEZZA riparte"
    );
    assert_eq!(app.bim_pending, None);

    answer(&mut app, "L");
    answer(&mut app, "270");
    assert_eq!(
        record::read(doc(&app)).default_height,
        Some(270.0),
        "storia: {}",
        history(&app)
    );
    assert!(
        history(&app).contains("altezza 270 cm = 2,70 m"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(active_command(&app), None);

    // Altezza e unità: due passi di annullamento.
    undo(&mut app);
    assert_eq!(record::read(doc(&app)).default_height, None);
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Centimetri));
    undo(&mut app);
    assert_eq!(record::read(doc(&app)).unit, None);
    assert_eq!(doc(&app).header.insertion_units, 0);

    // La riga intera: prima l'unità, poi il comando riparte con il suo valore.
    dispatch_line(&mut app, "AL_ALTEZZA L 2.70");
    assert_eq!(active_command(&app), Some("AL_UNITA"));
    assert_eq!(
        record::read(doc(&app)).default_height,
        None,
        "nessun valore in unità presunte"
    );
    answer(&mut app, "M");
    assert_eq!(record::read(doc(&app)).default_height, Some(2.7));
    assert!(
        history(&app).contains("altezza 2,70 m"),
        "storia: {}",
        history(&app)
    );
    assert_eq!(doc(&app).header.insertion_units, 0);

    // Uno script risponde all'unità nella stessa riga.
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Millimetri), 0);
    run(&mut app, "AL_ALTEZZA MM L 2700");
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Millimetri));
    assert_eq!(
        record::read(doc(&app)).default_height,
        Some(2700.0),
        "storia: {}",
        history(&app)
    );
    assert!(
        history(&app).contains("altezza 2700 mm = 2,70 m"),
        "storia: {}",
        history(&app)
    );
}

/// R21 anche per `AL_ALTEZZA`: in un layout senza finestra attiva si rifiuta,
/// senza domanda dell'unità, record né passi di annullamento.
#[test]
fn altezza_refuses_paper_space() {
    for (command, insunits) in [
        ("AL_ALTEZZA L 2.70", 6),
        ("AL_ALTEZZA", 0),
        ("AL_ALTEZZA S 3.00", 6),
        ("AL_ALTEZZA R", 6),
    ] {
        let mut app = fresh_app();
        load(
            &mut app,
            case_a(Form::Continua, DrawingUnit::Metri),
            insunits,
        );
        let i = app.active_tab;
        app.tabs[i].scene.set_current_layout("Layout1".to_string());
        assert!(app.tabs[i].scene.session.active_viewport.is_none(), "spazio carta");
        let before = rilievo_snapshot(&app);
        let steps = undo_steps(&app);

        run(&mut app, command);

        assert!(
            history(&app).contains(
                "AL_ALTEZZA: i comandi di ristrutturazione lavorano solo nello spazio modello."
            ),
            "{command}: {}",
            history(&app)
        );
        assert_eq!(active_command(&app), None, "{command}: nessuna domanda");
        assert_eq!(
            record::read(doc(&app)),
            record::ProjectRecord::default(),
            "{command}: nessun record"
        );
        assert_eq!(undo_steps(&app), steps, "{command}: nessun passo");
        assert_eq!(app.bim_pending, None);
        assert_eq!(rilievo_snapshot(&app), before);
    }
}

// ---------------------------------------------------------------- AL_ABACO

/// Le tabelle d'abaco dello spazio modello, in ordine di handle, con il loro
/// tipo e una copia della `TABLE`.
fn abaco_tables(app: &OpenCADStudio) -> Vec<(Handle, TableKind, Table)> {
    let mut tables: Vec<(Handle, TableKind, Table)> = tables_in(doc(app))
        .into_iter()
        .map(|(handle, kind)| match doc(app).get_entity(handle) {
            Some(EntityType::Table(table)) => (handle, kind, table.as_ref().clone()),
            other => panic!("non è una TABLE: {other:?}"),
        })
        .collect();
    tables.sort_by_key(|(handle, _, _)| handle.value());
    tables
}

/// La tabella d'abaco del tipo `kind` (una sola).
fn abaco_table(app: &OpenCADStudio, kind: TableKind) -> (Handle, Table) {
    let found: Vec<(Handle, Table)> = abaco_tables(app)
        .into_iter()
        .filter(|(_, k, _)| *k == kind)
        .map(|(handle, _, table)| (handle, table))
        .collect();
    let [one] = &found[..] else {
        panic!("{kind:?}: {} tabelle", found.len())
    };
    one.clone()
}

/// I testi non vuoti delle celle, riga per riga.
fn cell_texts(table: &Table) -> Vec<String> {
    (0..table.row_count())
        .flat_map(|row| (0..table.column_count()).map(move |col| (row, col)))
        .filter_map(|(row, col)| table.cell_text(row, col))
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .collect()
}

fn has_text(table: &Table, text: &str) -> bool {
    cell_texts(table).iter().any(|t| t == text)
}

/// La cella sotto la colonna `header` della riga il cui locale (seconda
/// colonna della tabella dei locali) è `name`.
fn room_cell<'a>(table: &'a Table, name: &str, header: &str) -> Option<&'a str> {
    let col = (0..table.column_count()).find(|&col| {
        table
            .cell_text(1, col)
            .is_some_and(|text| text.starts_with(header))
    })?;
    let row = (2..table.row_count()).find(|&row| table.cell_text(row, 1) == Some(name))?;
    table.cell_text(row, col)
}

/// I testi (`MTEXT`) del blocco di visualizzazione `*T` della tabella,
/// cercato per riferimento (una tabella riletta da un DWG ha solo quello) o
/// per nome (una tabella riscritta): ciò che disegnano ArchLine
/// (`render_graph`), AutoCAD ed ezdxf.
fn block_texts(doc: &Document, table: &Table) -> Vec<String> {
    let record = table
        .block_record_handle
        .and_then(|handle| doc.block_records.iter().find(|r| r.handle == handle))
        .or_else(|| doc.block_records.get(&table.block_name))
        .unwrap_or_else(|| panic!("manca il blocco {:?}", table.block_name));
    record
        .entity_handles
        .iter()
        .filter_map(|handle| match doc.get_entity(*handle) {
            Some(EntityType::MText(text)) => Some(text.value.clone()),
            _ => None,
        })
        .collect()
}

/// Nessuna `TABLE`, in nessuno spazio.
fn no_tables(app: &OpenCADStudio) -> bool {
    !doc(app)
        .entities()
        .any(|entity| matches!(entity, EntityType::Table(_)))
}

/// Il caso A in metri con il tramezzo demolito, i locali di fatto A (12,00
/// m²) e B (11,70 m²) e l'altezza predefinita 2,70: ciò che `AL_ABACO`
/// legge (spec parte 2, §7, caso A).
fn app_with_abaco_input() -> OpenCADStudio {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_DEMOLISCI 4.05,0 4.05,3 N");
    run(&mut app, "AL_LOCALE 2,1.5 A");
    run(&mut app, "AL_LOCALE 6,1.5 B");
    run(&mut app, "AL_ALTEZZA L 2.70");
    assert_eq!(zones_in(doc(&app)).len(), 1, "storia: {}", history(&app));
    assert_eq!(
        rooms_in(doc(&app)).len(),
        4,
        "contorno e testo di A e B, storia: {}",
        history(&app)
    );
    assert_eq!(record::read(doc(&app)).default_height, Some(2.7));
    app
}

/// Spec parte 2, §5.2 (Ruling D): `AL_ABACO 20,0` scrive le tabelle
/// Demolizioni e Locali (niente zone nuove: nessuna tabella Nuove), la prima
/// in (20; 0) e la seconda sotto; il layer `AL-ABACO` è un passo a sé. Un
/// secondo lancio senza cambi non crea copie né passi; dopo una modifica del
/// rilievo la tabella cambiata si sostituisce dove si trova, stesso handle, in
/// un passo. Annullando: la tabella di prima, poi via le tabelle, poi via il
/// layer.
#[test]
fn abaco_writes_tables_then_replaces_them_in_place() {
    let mut app = app_with_abaco_input();
    let survey = rilievo_snapshot(&app);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_ABACO 20,0");

    let log = history(&app);
    let tables = abaco_tables(&app);
    let kinds: Vec<TableKind> = tables.iter().map(|(_, kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        [TableKind::Demolizioni, TableKind::Locali],
        "storia: {log}"
    );
    let (demolizioni, locali) = (&tables[0].2, &tables[1].2);
    assert!(near(demolizioni.insertion_point, [20.0, 0.0]));
    assert!((locali.insertion_point.x - 20.0).abs() < 1e-9, "allineata");
    assert!(
        locali.insertion_point.y < -demolizioni.total_height(),
        "sotto la prima: {:?}",
        locali.insertion_point
    );
    for value in ["D1", "3,00", "0,10", "0,30", "2,70 (ereditata)", "8,10", "0,81"] {
        assert!(
            has_text(demolizioni, value),
            "{value}: {:?}",
            cell_texts(demolizioni)
        );
    }
    // Con il tramezzo demolito A e B diventano un locale di progetto solo,
    // «A + B» da confermare (spec parte 2, §7, caso A): quattro righe.
    for value in ["A", "B", "12,00", "11,70", "32,40", "31,59", "A + B", "24,00"] {
        assert!(has_text(locali, value), "{value}: {:?}", cell_texts(locali));
    }
    assert!(tables.iter().all(|(_, _, t)| t.common.layer == LAYER_ABACO));
    assert_eq!(layer_color(&app, LAYER_ABACO), Some(Color::from_index(7)));
    assert!(doc(&app).app_ids.contains(APP_ABACO));
    assert_eq!(undo_steps(&app), steps + 2, "il layer, poi le tabelle");
    assert!(
        log.contains("AL_ABACO: tabelle create: 2; sostituite: 0."),
        "storia: {log}"
    );
    assert!(
        log.contains("AL_ABACO: righe: 4; incomplete: 0."),
        "storia: {log}"
    );
    assert!(
        comes_after(
            &log,
            "AL_ABACO: righe: 4; incomplete: 0.",
            "Locali A + B fusi in uno (24,00 m²): nome da confermare."
        ),
        "gli avvisi dell'abaco dopo il conteggio, storia: {log}"
    );
    assert_eq!(active_command(&app), None);
    assert_eq!(rilievo_snapshot(&app), survey, "il rilievo non si tocca");

    // Di nuovo, nulla è cambiato: nessuna copia, nessun passo.
    forget_history(&mut app);
    run(&mut app, "AL_ABACO 20,0");
    assert_eq!(abaco_tables(&app), tables, "storia: {}", history(&app));
    assert_eq!(undo_steps(&app), steps + 2);
    assert!(
        history(&app).contains("AL_ABACO: le tabelle sono già aggiornate."),
        "storia: {}",
        history(&app)
    );

    // Il rilievo cambia (A da 12,00 a 11,70 m²): la tabella dei locali si
    // riscrive dove si trova, con lo stesso handle, in un passo.
    move_tramezzo_face(&mut app);
    forget_history(&mut app);
    run(&mut app, "AL_ABACO");
    let after = abaco_tables(&app);
    assert_eq!(after.len(), 2, "nessuna copia, storia: {}", history(&app));
    for ((handle, kind, old), (new_handle, new_kind, new)) in tables.iter().zip(&after) {
        assert_eq!((handle, kind), (new_handle, new_kind));
        assert_eq!(new.insertion_point, old.insertion_point, "{kind:?}");
    }
    assert_eq!(after[0].2, tables[0].2, "le demolizioni non cambiano");
    assert!(
        !has_text(&after[1].2, "12,00"),
        "{:?}",
        cell_texts(&after[1].2)
    );
    // Il numero di A nella sua riga (B valeva già 11,70).
    assert_eq!(room_cell(&tables[1].2, "A", "Fatto"), Some("12,00"));
    assert_eq!(
        room_cell(&after[1].2, "A", "Fatto"),
        Some("11,70"),
        "{:?}",
        cell_texts(&after[1].2)
    );
    assert_eq!(undo_steps(&app), steps + 3, "un passo");
    assert!(
        history(&app).contains("AL_ABACO: tabelle create: 0; sostituite: 1."),
        "storia: {}",
        history(&app)
    );

    // Annullando: la tabella di prima, poi via le tabelle, poi via il layer.
    undo(&mut app);
    assert_eq!(abaco_tables(&app), tables);
    undo(&mut app);
    assert!(abaco_tables(&app).is_empty());
    assert!(doc(&app).layers.contains(LAYER_ABACO), "il layer resta");
    undo(&mut app);
    assert!(!doc(&app).layers.contains(LAYER_ABACO));
}

/// `text` è tra i testi del blocco (o in uno di loro).
fn has(texts: &[String], text: &str) -> bool {
    texts.iter().any(|t| t.contains(text))
}

/// Critical della revisione finale: la tabella riscritta da `AL_ABACO` non
/// mostra più i numeri vecchi. Una `TABLE` col riferimento al suo blocco `*T`
/// si disegna dal blocco (`render_graph`), e la scena lo ridisegna dalle celle
/// solo per una tabella senza riferimento (`Scene::bump_entities`). Dopo la
/// sostituzione i testi del blocco, cercato per nome, sono quelli nuovi (B di
/// progetto 4,10 × 3,00 = 12,30, variazione +0,60) e non c'è il 12,00 di A di
/// prima, in memoria e nel DWG salvato. Un altro lancio senza cambi non lascia
/// passi; annullando, la tabella e il blocco di prima.
/// Da upstream v2026.45 il testo di una cella va a capo dentro la colonna
/// (con i margini dello stile tabella) e la riga cresce: nelle tabelle
/// d'abaco nessuna riga deve crescere, né per i margini dello stile Standard
/// (1,5 unità, in un disegno in metri) né per una colonna stretta.
#[test]
fn abaco_rows_keep_their_height_no_cell_wraps() {
    let mut app = app_with_abaco_input();
    run(&mut app, "AL_ABACO 20,0");
    let tables = abaco_tables(&app);
    assert!(!tables.is_empty());
    for (_, kind, table) in tables {
        let first = table.rows[0].height;
        for (index, row) in table.rows.iter().enumerate() {
            assert!(
                (row.height - first).abs() < 1e-9,
                "{kind:?}, riga {index}: alta {} invece di {first}",
                row.height
            );
        }
    }
}

#[test]
fn abaco_replacement_redraws_the_table_block() {
    let mut app = app_with_abaco_input();
    run(&mut app, "AL_ABACO 20,0");
    let (handle, before) = abaco_table(&app, TableKind::Locali);
    assert!(
        before.block_record_handle.is_some(),
        "la scena ha disegnato il blocco {:?}",
        before.block_name
    );
    let old_texts = block_texts(doc(&app), &before);
    assert!(
        has(&old_texts, "12,00") && !has(&old_texts, "12,30"),
        "{old_texts:?}"
    );
    let table_blocks = |app: &OpenCADStudio| {
        doc(app)
            .block_records
            .iter()
            .filter(|r| r.name.starts_with("*T"))
            .count()
    };
    let blocks = table_blocks(&app);
    move_tramezzo_face(&mut app);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_ABACO");

    let log = history(&app);
    assert!(
        log.contains("AL_ABACO: tabelle create: 0; sostituite: 1."),
        "storia: {log}"
    );
    let (same, after) = abaco_table(&app, TableKind::Locali);
    assert_eq!(same, handle);
    assert_eq!(after.block_name, before.block_name, "stesso blocco");
    assert_eq!(table_blocks(&app), blocks, "nessun blocco in più");
    assert_eq!(
        room_cell(&after, "B", "Progetto"),
        Some("12,30"),
        "{:?}",
        cell_texts(&after)
    );
    let texts = block_texts(doc(&app), &after);
    assert!(has(&texts, "12,30") && has(&texts, "+0,60"), "{texts:?}");
    assert!(
        !has(&texts, "12,00") && !has(&texts, "A + B"),
        "numeri vecchi nel blocco: {texts:?}"
    );

    // Salvato e riletto: il blocco del DWG è quello nuovo.
    let tmp = TempDir::new("abaco_blocco");
    let path = tmp.path().join("abaco.dwg");
    crate::io::save_as_version(doc(&app), &path, doc(&app).version).unwrap();
    let loaded = crate::io::load_file(&path).unwrap();
    let Some(EntityType::Table(saved)) = loaded.get_entity(handle) else {
        panic!("tabella dei locali nel DWG")
    };
    let texts = block_texts(&loaded, saved);
    assert!(
        has(&texts, "12,30") && !has(&texts, "12,00"),
        "DWG: {texts:?}"
    );

    // Di nuovo, nulla è cambiato: nessun passo.
    run(&mut app, "AL_ABACO");
    assert_eq!(undo_steps(&app), steps + 1, "storia: {}", history(&app));

    // Annullando, la tabella e il suo blocco di prima.
    undo(&mut app);
    let (_, restored) = abaco_table(&app, TableKind::Locali);
    assert_eq!(restored, before);
    let texts = block_texts(doc(&app), &restored);
    assert!(
        has(&texts, "12,00") && !has(&texts, "12,30"),
        "dopo l'annullamento: {texts:?}"
    );
}

/// Ruling X (revisione finale): in un disegno R2000 la `TABLE` non è
/// provata (lo spike del Task 7 va dal 2004 in poi): `AL_ABACO` la scrive e
/// lo dice; dal 2004 nessun avviso.
#[test]
fn abaco_warns_that_tables_are_not_proven_in_r2000() {
    for (version, warned) in [
        (document::DxfVersion::AC1015, true),
        (document::DxfVersion::AC1018, false),
        (document::DxfVersion::AC1032, false),
    ] {
        let mut app = app_with_abaco_input();
        let i = app.active_tab;
        app.tabs[i].scene.session.document.version = version;
        forget_history(&mut app);

        run(&mut app, "AL_ABACO 20,0");

        let log = history(&app);
        assert_eq!(abaco_tables(&app).len(), 2, "{version:?}: storia: {log}");
        assert_eq!(
            log.contains("TABLE non provata in formato R2000: da verificare in AutoCAD."),
            warned,
            "{version:?}: storia: {log}"
        );
    }
}

/// Senza zone né locali: un messaggio, nessuna tabella, nessun layer, nessun
/// passo, e l'unità non si chiede.
#[test]
fn abaco_without_zones_or_rooms_creates_nothing() {
    for insunits in [6, 0] {
        let mut app = fresh_app();
        load(
            &mut app,
            case_a(Form::Continua, DrawingUnit::Metri),
            insunits,
        );
        let steps = undo_steps(&app);

        run(&mut app, "AL_ABACO 20,0");

        assert!(
            history(&app)
                .contains("AL_ABACO: nessuna zona né locale nel disegno: nessuna tabella."),
            "{insunits}: {}",
            history(&app)
        );
        assert!(no_tables(&app), "{insunits}");
        assert!(!doc(&app).layers.contains(LAYER_ABACO), "{insunits}");
        assert_eq!(undo_steps(&app), steps, "{insunits}");
        assert_eq!(active_command(&app), None, "{insunits}");
        assert_eq!(record::read(doc(&app)), record::ProjectRecord::default());
    }
}

/// L'abaco legge e basta: rilievo, zone, locali, record e `INSUNITS` restano
/// com'erano (stessi handle, geometria e attributi).
#[test]
fn abaco_does_not_touch_the_survey() {
    let mut app = app_with_abaco_input();
    let survey = rilievo_snapshot(&app);
    let zones = on_layer(&app, LAYER_DEMOLIZIONI);
    let rooms = on_layer(&app, LAYER_LOCALI);
    let rec = record::read(doc(&app));

    run(&mut app, "AL_ABACO 20,0");

    assert_eq!(abaco_tables(&app).len(), 2, "storia: {}", history(&app));
    assert_eq!(rilievo_snapshot(&app), survey);
    assert_eq!(on_layer(&app, LAYER_DEMOLIZIONI), zones);
    assert_eq!(on_layer(&app, LAYER_LOCALI), rooms);
    assert_eq!(record::read(doc(&app)), rec);
    assert_eq!(doc(&app).header.insertion_units, 6);
}

/// Due copie della tabella dei locali (un COPY fatto a mano): dopo una
/// modifica del rilievo si riscrivono tutte e due, ognuna dove si trova;
/// nessuna tabella nuova, un passo.
#[test]
fn abaco_replaces_every_duplicate_copy() {
    let mut app = app_with_abaco_input();
    run(&mut app, "AL_ABACO 20,0");
    let (original, table) = abaco_table(&app, TableKind::Locali);
    let mut copy = table.clone();
    copy.insertion_point.x += 40.0;
    let i = app.active_tab;
    let copy = app.tabs[i]
        .scene
        .add_entity_clone(EntityType::Table(Box::new(copy)));
    assert_eq!(abaco_tables(&app).len(), 3);
    move_tramezzo_face(&mut app);
    let steps = undo_steps(&app);

    run(&mut app, "AL_ABACO");

    let tables = abaco_tables(&app);
    assert_eq!(tables.len(), 3, "storia: {}", history(&app));
    for (handle, x) in [(original, 20.0), (copy, 60.0)] {
        let (_, _, table) = tables.iter().find(|(h, _, _)| *h == handle).unwrap();
        assert!((table.insertion_point.x - x).abs() < 1e-9, "{handle:?}");
        assert!(
            !has_text(table, "12,00"),
            "{handle:?}: {:?}",
            cell_texts(table)
        );
        assert!(has_text(table, "11,70"), "{handle:?}");
    }
    assert_eq!(undo_steps(&app), steps + 1);
}

/// Una tabella su un layer bloccato non si tocca e si conta; non se ne crea
/// un'altra al suo posto.
#[test]
fn abaco_skips_a_table_on_a_locked_layer_and_counts_it() {
    let mut app = app_with_abaco_input();
    run(&mut app, "AL_ABACO 20,0");
    let (locali, _) = abaco_table(&app, TableKind::Locali);
    let i = app.active_tab;
    move_to_layer(&mut app.tabs[i].scene.session.document, locali, "BLOCCATO");
    app.tabs[i]
        .scene
        .session
        .document
        .layers
        .get_mut("BLOCCATO")
        .expect("layer")
        .lock();
    let locked = entity_of(&app, locali);
    move_tramezzo_face(&mut app);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_ABACO");

    let log = history(&app);
    assert_eq!(entity_of(&app, locali), locked, "storia: {log}");
    assert_eq!(abaco_tables(&app).len(), 2, "nessuna copia, storia: {log}");
    assert!(
        log.contains("Tabelle d'abaco su layer bloccati non aggiornate: 1."),
        "storia: {log}"
    );
    assert_eq!(undo_steps(&app), steps, "le demolizioni non cambiano");
}

/// Cancellata la tabella delle demolizioni, `AL_ABACO` ricrea solo quella,
/// sotto l'ultima esistente (i locali), e lascia l'altra dov'è.
#[test]
fn abaco_recreates_only_the_missing_table_below_the_last() {
    let mut app = app_with_abaco_input();
    run(&mut app, "AL_ABACO 20,0");
    let (demolizioni, _) = abaco_table(&app, TableKind::Demolizioni);
    let (locali, locali_table) = abaco_table(&app, TableKind::Locali);
    let i = app.active_tab;
    app.tabs[i].scene.erase_entities(&[demolizioni]);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_ABACO");

    let log = history(&app);
    let (new, table) = abaco_table(&app, TableKind::Demolizioni);
    assert_ne!(new, demolizioni, "storia: {log}");
    assert_eq!(
        abaco_table(&app, TableKind::Locali),
        (locali, locali_table.clone())
    );
    assert!((table.insertion_point.x - locali_table.insertion_point.x).abs() < 1e-9);
    assert!(
        table.insertion_point.y < locali_table.insertion_point.y - locali_table.total_height(),
        "sotto i locali: {:?}",
        table.insertion_point
    );
    assert!(
        log.contains("AL_ABACO: tabelle create: 1; sostituite: 0."),
        "storia: {log}"
    );
    assert_eq!(undo_steps(&app), steps + 1);
}

/// Da script, senza punto e senza tabelle, a destra dell'estensione dello
/// spazio modello con un margine pari alla larghezza della tabella più larga,
/// in alto; da una persona lo stesso comando chiede il punto.
#[test]
fn abaco_script_without_point_goes_right_of_the_extents() {
    let mut app = app_with_abaco_input();
    let i = app.active_tab;
    let (_, max) = app.tabs[i].scene.model_space_extents().expect("estensione");
    assert!(max.x > 8.0, "{max:?}");

    app.scripted_dispatch = true;
    dispatch_line(&mut app, "AL_ABACO");
    app.scripted_dispatch = false;

    let tables = abaco_tables(&app);
    assert_eq!(tables.len(), 2, "storia: {}", history(&app));
    let width = tables
        .iter()
        .map(|(_, _, table)| table.total_width())
        .fold(0.0, f64::max);
    let first = &tables[0].2;
    assert!(
        (first.insertion_point.x - (f64::from(max.x) + width)).abs() < 1e-6,
        "{:?}, estensione {max:?}, larghezza {width}",
        first.insertion_point
    );
    assert!((first.insertion_point.y - f64::from(max.y)).abs() < 1e-6);
    assert_eq!(active_command(&app), None);

    // Da una persona: il punto si chiede, e il clic scrive le tabelle lì.
    let mut app = app_with_abaco_input();
    forget_history(&mut app);
    dispatch_line(&mut app, "AL_ABACO");
    assert_eq!(active_command(&app), Some("AL_ABACO"));
    assert!(
        history(&app).contains("AL_ABACO  Punto di inserimento delle tabelle:"),
        "storia: {}",
        history(&app)
    );
    assert!(abaco_tables(&app).is_empty());
    answer(&mut app, "30,5");
    let tables = abaco_tables(&app);
    assert_eq!(tables.len(), 2, "storia: {}", history(&app));
    assert!(near(tables[0].2.insertion_point, [30.0, 5.0]));
    assert_eq!(active_command(&app), None);
}

/// Con `INSUNITS` = 0 e nessuna unità nel record l'abaco chiede l'unità e
/// riparte con il suo punto; `INSUNITS` non si scrive. Senza altezza la riga
/// della demolizione è incompleta, e la riga di comando dice perché.
#[test]
fn abaco_asks_the_unit_when_insunits_is_zero() {
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 0);
    run(&mut app, "AL_DEMOLISCI M 4.05,0 4.05,3 N");
    assert_eq!(zones_in(doc(&app)).len(), 1, "storia: {}", history(&app));
    let i = app.active_tab;
    let rec = record::ProjectRecord {
        unit: None,
        ..record::read(doc(&app))
    };
    record::write(&mut app.tabs[i].scene.session.document, &rec);
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, "AL_ABACO 20,0");
    assert_eq!(
        active_command(&app),
        Some("AL_UNITA"),
        "storia: {}",
        history(&app)
    );
    assert!(
        history(&app).contains(
            "Unità del disegno non specificata (INSUNITS = 0). [Millimetri/Centimetri/Metri]:"
        ),
        "storia: {}",
        history(&app)
    );
    assert!(no_tables(&app));
    assert!(!doc(&app).layers.contains(LAYER_ABACO));
    assert_eq!(undo_steps(&app), steps);

    answer(&mut app, "M");
    let log = history(&app);
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Metri));
    assert_eq!(doc(&app).header.insertion_units, 0, "INSUNITS non si scrive");
    let tables = abaco_tables(&app);
    let [(_, TableKind::Demolizioni, table)] = &tables[..] else {
        panic!("storia: {log}")
    };
    assert!(near(table.insertion_point, [20.0, 0.0]));
    assert!(has_text(table, "n.d."), "{:?}", cell_texts(table));
    assert!(
        log.contains("AL_ABACO: righe: 1; incomplete: 1."),
        "storia: {log}"
    );
    assert!(
        log.contains("Riga D1 incompleta: altezza n.d."),
        "storia: {log}"
    );
    assert_eq!(app.bim_pending, None);
    assert_eq!(active_command(&app), None);
}

/// L'handle dell'oggetto stile tabella di nome `name` (senza badare alle
/// maiuscole).
fn table_style(doc: &Document, name: &str) -> Option<Handle> {
    doc.objects
        .iter()
        .find_map(|(handle, object)| match object {
            ObjectType::TableStyle(style) if style.name.eq_ignore_ascii_case(name) => {
                Some(*handle)
            }
            _ => None,
        })
}

/// Ruling Q (spec parte 2, §5.2): le tabelle create hanno lo stile tabella
/// corrente del disegno già in memoria, e dopo un DWG l'handle porta ancora
/// a quello stile; una tabella riscritta tiene lo stile che ha (scelto a
/// mano).
#[test]
fn abaco_tables_take_the_current_table_style() {
    let mut app = app_with_abaco_input();
    let current = doc(&app).header.current_table_style_name.clone();
    let style = table_style(doc(&app), &current).expect("stile tabella corrente");

    run(&mut app, "AL_ABACO 20,0");

    let tables = abaco_tables(&app);
    assert_eq!(tables.len(), 2, "storia: {}", history(&app));
    for (handle, kind, table) in &tables {
        assert_eq!(table.table_style_handle, Some(style), "{kind:?} {handle:?}");
    }

    let tmp = TempDir::new("abaco_style");
    let path = tmp.path().join("abaco.dwg");
    crate::io::save_as_version(doc(&app), &path, doc(&app).version).unwrap();
    let loaded = crate::io::load_file(&path).unwrap();
    let reloaded = tables_in(&loaded);
    assert_eq!(reloaded.len(), 2);
    for (handle, kind) in reloaded {
        let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
            panic!("{kind:?}")
        };
        let object = table
            .table_style_handle
            .and_then(|handle| loaded.objects.get(&handle));
        assert!(
            matches!(object, Some(ObjectType::TableStyle(s)) if s.name.eq_ignore_ascii_case(&current)),
            "{kind:?}: {object:?}"
        );
    }

    // Uno stile scelto a mano sulla tabella dei locali resta quando la
    // tabella si riscrive.
    let (locali, _) = abaco_table(&app, TableKind::Locali);
    let i = app.active_tab;
    let document = &mut app.tabs[i].scene.session.document;
    let mine = document.allocate_handle();
    let mut own = TableStyle::standard();
    own.name = "Mio".into();
    own.handle = mine;
    document.objects.insert(mine, ObjectType::TableStyle(Box::new(own)));
    let Some(EntityType::Table(table)) = document.get_entity_mut(locali) else {
        panic!("tabella dei locali")
    };
    table.table_style_handle = Some(mine);
    move_tramezzo_face(&mut app);

    run(&mut app, "AL_ABACO");

    let (handle, table) = abaco_table(&app, TableKind::Locali);
    assert_eq!(handle, locali);
    assert!(
        has_text(&table, "11,70") && !has_text(&table, "12,00"),
        "riscritta: {:?}",
        cell_texts(&table)
    );
    assert_eq!(table.table_style_handle, Some(mine));
}

/// Ruling Q: senza uno stile tabella corrente risolvibile le tabelle nascono
/// senza stile, senza errori né messaggi in più.
#[test]
fn abaco_without_a_current_table_style_leaves_none() {
    let mut app = app_with_abaco_input();
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.current_table_style_name = "NESSUNO".into();
    let revision = app.command_line.error_revision;
    forget_history(&mut app);

    run(&mut app, "AL_ABACO 20,0");

    let tables = abaco_tables(&app);
    assert_eq!(tables.len(), 2, "storia: {}", history(&app));
    assert!(tables.iter().all(|(_, _, t)| t.table_style_handle.is_none()));
    assert_eq!(app.command_line.error_revision, revision);
    assert!(
        !history(&app).to_lowercase().contains("stile"),
        "storia: {}",
        history(&app)
    );
}

// ------------------------------------------------------------ AL_ABACO_CSV

const CSV_HEADER: &str = "tipo;codice;descrizione;parti;lunghezza;larghezza;altezza;detrai;\
    quantita;um;stato_altezza;fonte;note";

/// La riga D1 del caso A demolito con l'altezza 2,70, fino alla fonte esclusa.
const CSV_D1: &str = "demolizione;D1;Demolizione muro spessore 0,100;1,0000;3,0000;0,1000;\
    2,7000;no;0,8100;m³;ereditata;zona ";

/// Le righe del CSV `path`, dopo il BOM (nei casi di prova nessun campo ha un
/// a capo).
fn csv_lines(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let text = text.strip_prefix('\u{FEFF}').expect("BOM UTF-8 in testa");
    let body = text.strip_suffix("\r\n").expect("ultima riga con CRLF");
    body.split("\r\n").map(str::to_string).collect()
}

/// I nomi dei file nella cartella, in ordine: nessun file temporaneo resta.
fn dir_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Spec parte 2, §5.3: da script `AL_ABACO_CSV <percorso>` scrive il CSV in
/// una cartella nuova: le righe complete del caso A (la demolizione e i
/// locali), senza file temporanei accanto; la riga di comando dice il file, le
/// righe e gli avvisi. Il disegno non cambia.
#[test]
fn abaco_csv_writes_file_in_a_new_folder() {
    let tmp = TempDir::new("abaco_csv");
    let path = tmp.path().join("abaco.csv");
    let mut app = app_with_abaco_input();
    let survey = rilievo_snapshot(&app);
    let rec = record::read(doc(&app));
    let steps = undo_steps(&app);
    forget_history(&mut app);

    run(&mut app, &format!("AL_ABACO_CSV {}", path.display()));

    let log = history(&app);
    let lines = csv_lines(&path);
    assert_eq!(lines[0], CSV_HEADER, "storia: {log}");
    let codes: Vec<&str> = lines[1..]
        .iter()
        .map(|line| line.split(';').nth(1).unwrap())
        .collect();
    assert_eq!(codes, ["D1", "LF1", "LF2", "LP1"], "storia: {log}");
    assert!(lines[1].starts_with(CSV_D1), "{}", lines[1]);
    assert!(
        lines[2].starts_with("locale di fatto;LF1;A;1,0000;12,0000;;;no;12,0000;m²;ereditata;locale A;"),
        "{}",
        lines[2]
    );
    assert_eq!(dir_entries(tmp.path()), ["abaco.csv"], "nessun file temporaneo");
    assert!(
        log.contains(&format!("AL_ABACO_CSV: scritto {}.", path.display())),
        "storia: {log}"
    );
    assert!(
        log.contains("AL_ABACO_CSV: righe: 4; incomplete escluse: 0."),
        "storia: {log}"
    );
    assert!(
        comes_after(
            &log,
            "AL_ABACO_CSV: righe: 4; incomplete escluse: 0.",
            "Locali A + B fusi in uno (24,00 m²): nome da confermare."
        ),
        "gli avvisi dopo il conteggio, storia: {log}"
    );
    assert_eq!(active_command(&app), None);
    assert_eq!(app.active_modal, None);
    assert_eq!(rilievo_snapshot(&app), survey, "il rilievo non si tocca");
    assert_eq!(record::read(doc(&app)), rec);
    assert_eq!(undo_steps(&app), steps, "nessun passo");
    assert!(no_tables(&app));
}

/// Da script un file esistente non si riscrive mai: niente è scritto, né lì
/// né accanto, e la riga di comando lo dice.
#[test]
fn abaco_csv_never_overwrites_from_script() {
    let tmp = TempDir::new("abaco_csv_rifiuto");
    let path = tmp.path().join("abaco.csv");
    std::fs::write(&path, MARKER).unwrap();
    let before = mtimes(&[path.clone()]);
    let mut app = app_with_abaco_input();
    forget_history(&mut app);
    let revision = app.command_line.error_revision;

    run(&mut app, &format!("AL_ABACO_CSV {}", path.display()));

    let log = history(&app);
    assert!(marked(&path), "file non riscritto, storia: {log}");
    assert_eq!(mtimes(&[path.clone()]), before);
    assert_eq!(dir_entries(tmp.path()), ["abaco.csv"], "niente accanto");
    assert!(
        log.contains(&format!(
            "AL_ABACO_CSV: il file {} esiste già: non si sovrascrive. Niente è stato scritto.",
            path.display()
        )),
        "storia: {log}"
    );
    assert!(!log.contains("AL_ABACO_CSV: scritto"), "storia: {log}");
    assert_ne!(app.command_line.error_revision, revision, "è un errore");
}

/// Da script il percorso è obbligatorio: senza (o vuoto tra virgolette) un
/// errore, nessuna finestra, nessuna domanda.
#[test]
fn abaco_csv_script_needs_a_path() {
    for line in ["AL_ABACO_CSV", "AL_ABACO_CSV \"\""] {
        let mut app = app_with_abaco_input();
        forget_history(&mut app);

        run(&mut app, line);

        let log = history(&app);
        assert!(
            log.contains(
                "AL_ABACO_CSV: serve il percorso del file (AL_ABACO_CSV <percorso>). \
                 Niente è stato scritto."
            ),
            "{line}: storia: {log}"
        );
        assert!(!log.contains("righe:"), "{line}: niente calcolato, storia: {log}");
        assert_eq!(active_command(&app), None, "{line}");
        assert_eq!(app.active_modal, None, "{line}");
        assert_eq!(app.bim_pending, None, "{line}");
    }
}

/// Con `INSUNITS` = 0 e nessuna unità nel record si chiede l'unità e si
/// riparte con lo stesso percorso; `INSUNITS` non si scrive. Senza altezza la
/// demolizione è incompleta: il CSV ha solo l'intestazione e la riga di
/// comando dice quante righe restano fuori e perché.
#[test]
fn abaco_csv_asks_the_unit_when_insunits_is_zero() {
    let tmp = TempDir::new("abaco_csv_unita");
    let path = tmp.path().join("abaco.csv");
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 0);
    run(&mut app, "AL_DEMOLISCI M 4.05,0 4.05,3 N");
    assert_eq!(zones_in(doc(&app)).len(), 1, "storia: {}", history(&app));
    let i = app.active_tab;
    let rec = record::ProjectRecord {
        unit: None,
        ..record::read(doc(&app))
    };
    record::write(&mut app.tabs[i].scene.session.document, &rec);
    forget_history(&mut app);

    run(&mut app, &format!("AL_ABACO_CSV {}", path.display()));
    assert_eq!(
        active_command(&app),
        Some("AL_UNITA"),
        "storia: {}",
        history(&app)
    );
    assert!(
        history(&app).contains(
            "Unità del disegno non specificata (INSUNITS = 0). [Millimetri/Centimetri/Metri]:"
        ),
        "storia: {}",
        history(&app)
    );
    assert!(!path.exists(), "niente prima dell'unità");

    answer(&mut app, "M");
    let log = history(&app);
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Metri));
    assert_eq!(doc(&app).header.insertion_units, 0, "INSUNITS non si scrive");
    assert_eq!(csv_lines(&path), [CSV_HEADER], "storia: {log}");
    assert!(
        log.contains("AL_ABACO_CSV: righe: 0; incomplete escluse: 1."),
        "storia: {log}"
    );
    assert!(
        log.contains("Riga D1 incompleta: altezza n.d."),
        "storia: {log}"
    );
    assert_eq!(app.bim_pending, None);
    assert_eq!(active_command(&app), None);
}

/// Il percorso dopo `AL_ABACO_CSV` è il resto della riga, spazi compresi, anche
/// tra virgolette; il runner degli script non prova il comando da solo
/// (`command_driver/utilities.rs`), quindi nessun «serve il percorso» prima
/// della scrittura.
#[test]
fn abaco_csv_path_with_spaces_from_a_script() {
    let tmp = TempDir::new("abaco_csv_spazi");
    let dir = tmp.path().join("Casa Rossi");
    std::fs::create_dir(&dir).unwrap();
    for (n, quoted) in [(1, false), (2, true)] {
        let path = dir.join(format!("abaco {n}.csv"));
        let arg = if quoted {
            format!("\"{}\"", path.display())
        } else {
            path.display().to_string()
        };
        let mut app = app_with_abaco_input();
        forget_history(&mut app);
        let revision = app.command_line.error_revision;

        run(&mut app, &format!("AL_ABACO_CSV {arg}"));

        let log = history(&app);
        assert!(path.is_file(), "{arg}: storia: {log}");
        assert!(csv_lines(&path)[1].starts_with(CSV_D1), "{arg}");
        assert!(!log.contains("serve il percorso"), "{arg}: storia: {log}");
        assert_eq!(
            app.command_line.error_revision, revision,
            "{arg}: nessun errore, storia: {log}"
        );
    }
}

/// Da una persona, senza percorso: righe e avvisi in riga di comando, poi la
/// finestra «Salva con nome» del sistema (il compito qui non si esegue: la
/// sua risposta arriva come messaggio). Annullata, niente è scritto; un file
/// esistente scelto nella finestra (che ha già chiesto se sovrascriverlo) si
/// riscrive, senza file temporanei accanto.
#[test]
fn abaco_csv_dialog_answer_writes_or_cancels() {
    let tmp = TempDir::new("abaco_csv_finestra");
    let path = tmp.path().join("abaco.csv");
    std::fs::write(&path, MARKER).unwrap();
    let mut app = app_with_abaco_input();
    forget_history(&mut app);

    let task = app.dispatch_command("AL_ABACO_CSV");
    drop(task);
    let log = history(&app);
    assert!(
        log.contains("AL_ABACO_CSV: righe: 4; incomplete escluse: 0."),
        "storia: {log}"
    );
    assert!(!log.contains("serve il percorso"), "storia: {log}");
    assert_eq!(active_command(&app), None);
    assert!(marked(&path));

    bim(&mut app, BimMsg::AbacoCsvPath(None, "non scritto".into()));
    assert!(
        history(&app).contains("AL_ABACO_CSV: annullato. Niente è stato scritto."),
        "storia: {}",
        history(&app)
    );
    assert!(marked(&path));

    let text = format!("\u{FEFF}{CSV_HEADER}\r\n");
    bim(&mut app, BimMsg::AbacoCsvPath(Some(path.clone()), text.clone()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert!(
        history(&app).contains(&format!("AL_ABACO_CSV: scritto {}.", path.display())),
        "storia: {}",
        history(&app)
    );
    assert_eq!(dir_entries(tmp.path()), ["abaco.csv"], "nessun file temporaneo");
}

/// R21 anche per `AL_ABACO`: in un layout senza finestra attiva si rifiuta,
/// senza domanda dell'unità, layer, tabelle né passi di annullamento.
#[test]
fn abaco_refuses_paper_space() {
    for (command, insunits) in [("AL_ABACO 20,0", 6), ("AL_ABACO", 0), ("AL_ABACO", 6)] {
        let mut app = fresh_app();
        load(
            &mut app,
            case_a(Form::Continua, DrawingUnit::Metri),
            insunits,
        );
        let i = app.active_tab;
        app.tabs[i].scene.set_current_layout("Layout1".to_string());
        assert!(app.tabs[i].scene.session.active_viewport.is_none(), "spazio carta");
        let before = rilievo_snapshot(&app);
        let steps = undo_steps(&app);

        run(&mut app, command);

        assert!(
            history(&app).contains(
                "AL_ABACO: i comandi di ristrutturazione lavorano solo nello spazio modello."
            ),
            "{command}: {}",
            history(&app)
        );
        assert_eq!(active_command(&app), None, "{command}: nessuna domanda");
        assert!(no_tables(&app), "{command}");
        assert!(!doc(&app).layers.contains(LAYER_ABACO), "{command}");
        assert_eq!(
            record::read(doc(&app)),
            record::ProjectRecord::default(),
            "{command}: nessun record"
        );
        assert_eq!(undo_steps(&app), steps, "{command}: nessun passo");
        assert_eq!(app.bim_pending, None);
        assert_eq!(rilievo_snapshot(&app), before);
    }
}

// ---------------------------------------------------------------------------
// Record BIM scritti prima del 2026-11-02 (seme/asse 1010, spessore 1040)
// ---------------------------------------------------------------------------

/// Un seme di progetto con il record come lo scriveva la versione precedente.
fn old_format_seed(name: &str, at: [f64; 2]) -> EntityType {
    let mut text = MText::new();
    text.value = name.into();
    text.insertion_point = Vector3::new(at[0], at[1], 0.0);
    text.height = 0.25;
    let mut record = ExtendedDataRecord::new(APP_LOCALE);
    let key = |t: &str| XDataValue::String(t.to_string());
    for value in [
        XDataValue::Integer16(1),
        key("fase"),
        key("progetto"),
        key("parte"),
        key("seme"),
        key("nome"),
        key(name),
        key("numero"),
        key(""),
        key("punto"),
        XDataValue::Point3D(Vector3::new(at[0], at[1], 0.0)),
        key("origine"),
        key("punto-interno"),
    ] {
        record.add_value(value);
    }
    text.common.extended_data.add_record(record);
    EntityType::MText(Box::new(text))
}

/// Aprire un disegno con record vecchi li porta al formato corrente: poi una
/// copia traslata è un altro locale e `AL_ALTEZZA` non tocca l'originale.
#[test]
fn opening_a_drawing_with_old_records_migrates_them_before_any_copy() {
    let mut source = Document::new();
    source.header.insertion_units = 6;
    source.add_entity(old_format_seed("Camera", [2.0, 1.5])).unwrap();
    let dir = std::env::temp_dir().join(format!("archline-migrate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vecchio.dxf");
    std::fs::write(&path, document::DxfWriter::new(&source).write_to_vec().unwrap()).unwrap();

    let mut app = fresh_app();
    let p = path.to_string_lossy().replace('\\', "\\\\");
    let opened = app.automation_op(&format!(r#"{{"op":"open","path":"{p}"}}"#));
    assert_eq!(opened["ok"], true, "{}", opened["error"]);

    let found = rooms_in(doc(&app));
    assert_eq!(found.len(), 1, "storia: {}", history(&app));
    let handle = found[0].0;
    let record = doc(&app)
        .get_entity(handle)
        .unwrap()
        .common()
        .extended_data
        .get_record(APP_LOCALE)
        .unwrap()
        .clone();
    assert!(
        record.values.contains(&XDataValue::Position3D(Vector3::new(2.0, 1.5, 0.0))),
        "il seme è una posizione dopo l'apertura: {:?}",
        record.values
    );

    // Una copia traslata del locale, selezionata da sola: altezza solo sua.
    let mut copy = doc(&app).get_entity(handle).unwrap().clone();
    crate::entities::traits::EntityTypeOps::apply_transform(
        &mut copy,
        &crate::command::EntityTransform::Translate(glam::DVec3::new(4.1, 0.0, 0.0)),
    );
    copy.common_mut().handle = Handle::NULL;
    let i = app.active_tab;
    let copy = app.tabs[i].scene.add_entity(copy);
    select(&mut app, &[copy]);
    run(&mut app, "AL_ALTEZZA S 3.2");
    let heights: Vec<(Handle, Option<f64>)> =
        rooms_in(doc(&app)).into_iter().map(|(h, room, _)| (h, room.height)).collect();
    assert!(heights.contains(&(copy, Some(3.2))), "{heights:?} {}", history(&app));
    assert!(heights.contains(&(handle, None)), "l'originale resta com'era: {heights:?}");

    let _ = std::fs::remove_dir_all(dir);
}

/// Una parte di locale di fatto (contorno o testo) con il suo record corrente.
fn fatto_part(part: RoomPart, seed: [f64; 2]) -> EntityType {
    let room = Room {
        phase: Phase::Fatto,
        name: "Camera".into(),
        number: String::new(),
        seed,
        height: None,
    };
    let values = crate::bim::rooms::encode(&room, part);
    let mut record = ExtendedDataRecord::new(APP_LOCALE);
    for value in values {
        record.add_value(value);
    }
    let mut entity = match part {
        RoomPart::Testo => {
            let mut text = MText::new();
            text.value = "Camera".into();
            text.insertion_point = Vector3::new(seed[0], seed[1], 0.0);
            text.height = 0.25;
            EntityType::MText(Box::new(text))
        }
        _ => {
            let mut outline = LwPolyline::new();
            outline.is_closed = true;
            for (x, y) in [(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)] {
                outline.vertices.push(document::entities::LwVertex::new(document::Vector2::new(
                    seed[0] - 2.0 + x,
                    seed[1] - 1.5 + y,
                )));
            }
            EntityType::LwPolyline(outline)
        }
    };
    entity.common_mut().extended_data.add_record(record);
    entity
}

/// Il caso del terzo rapporto del 2026-11-02: copia di un locale, etichetta
/// dell'originale portata sul seme della copia, `AL_ALTEZZA S` sull'etichetta
/// originale. Il disegno non dice quale contorno è suo: il comando si rifiuta,
/// non cambia niente e dice perché.
#[test]
fn altezza_refuses_a_label_that_cannot_be_matched_with_certainty() {
    let mut app = fresh_app();
    load(&mut app, vec![], 6);
    let shift = |entity: &EntityType| {
        let mut copy = entity.clone();
        crate::entities::traits::EntityTypeOps::apply_transform(
            &mut copy,
            &crate::command::EntityTransform::Translate(glam::DVec3::new(10.0, 0.0, 0.0)),
        );
        copy
    };
    let (outline, label) =
        (fatto_part(RoomPart::Contorno, [2.0, 1.5]), fatto_part(RoomPart::Testo, [2.0, 1.5]));
    let i = app.active_tab;
    app.tabs[i].scene.add_entity(outline.clone());
    let original_label = app.tabs[i].scene.add_entity(shift(&label));
    app.tabs[i].scene.add_entity(shift(&outline));
    app.tabs[i].scene.add_entity(shift(&label));
    forget_history(&mut app);

    select(&mut app, &[original_label]);
    run(&mut app, "AL_ALTEZZA S 3.2");
    let text = history(&app);
    assert!(text.contains("non si abbinano con certezza"), "{text}");
    assert!(
        rooms_in(doc(&app)).iter().all(|(_, room, _)| room.height.is_none()),
        "nessuna altezza scritta"
    );
}

/// La variante del quarto rapporto: etichetta della copia spostata di un metro
/// e etichetta dell'originale portata sul seme del contorno della copia.
/// Una corrispondenza esatta più un'etichetta staccata non è certa: rifiuto.
#[test]
fn altezza_refuses_an_exact_match_plus_a_detached_label() {
    let mut app = fresh_app();
    load(&mut app, vec![], 6);
    let shift = |entity: &EntityType, by: [f64; 2]| {
        let mut copy = entity.clone();
        crate::entities::traits::EntityTypeOps::apply_transform(
            &mut copy,
            &crate::command::EntityTransform::Translate(glam::DVec3::new(by[0], by[1], 0.0)),
        );
        copy
    };
    let (outline, label) =
        (fatto_part(RoomPart::Contorno, [2.0, 1.5]), fatto_part(RoomPart::Testo, [2.0, 1.5]));
    let i = app.active_tab;
    app.tabs[i].scene.add_entity(outline.clone());
    let original_label = app.tabs[i].scene.add_entity(shift(&label, [10.0, 0.0]));
    app.tabs[i].scene.add_entity(shift(&outline, [10.0, 0.0]));
    app.tabs[i].scene.add_entity(shift(&label, [10.0, 1.0]));
    forget_history(&mut app);

    select(&mut app, &[original_label]);
    run(&mut app, "AL_ALTEZZA S 3.2");
    assert!(history(&app).contains("non si abbinano con certezza"), "{}", history(&app));
    assert!(
        rooms_in(doc(&app)).iter().all(|(_, room, _)| room.height.is_none()),
        "nessuna altezza scritta"
    );
}

/// Le due riproduzioni del quinto rapporto sul percorso reale: la copia si fa
/// con `Scene::copy_entities` (come COPY), poi si porta un'etichetta sul seme
/// dell'altro locale. L'etichetta resta del suo locale e `AL_ALTEZZA` cambia il
/// contorno giusto.
#[test]
fn a_copy_made_by_the_app_keeps_each_label_with_its_own_room() {
    let mut app = fresh_app();
    load(&mut app, vec![], 6);
    let i = app.active_tab;
    let outline = app.tabs[i].scene.add_entity(fatto_part(RoomPart::Contorno, [2.0, 1.5]));
    let label = app.tabs[i].scene.add_entity(fatto_part(RoomPart::Testo, [2.0, 1.5]));
    let copies = app.tabs[i].scene.copy_entities(
        &[outline, label],
        &crate::command::EntityTransform::Translate(glam::DVec3::new(10.0, 0.0, 0.0)),
    );
    let (copy_outline, copy_label) = (copies[0], copies[1]);
    assert!(crate::bim::rooms::ambiguous_parts(doc(&app)).is_empty());

    // Etichetta dell'originale sul seme della copia, e quella della copia
    // sul seme dell'originale.
    for (handle, by) in [(label, 10.0), (copy_label, -10.0)] {
        app.tabs[i].scene.transform_entities(
            &[handle],
            &crate::command::EntityTransform::Translate(glam::DVec3::new(by, 0.0, 0.0)),
        );
    }
    select(&mut app, &[label]);
    run(&mut app, "AL_ALTEZZA S 3.2");
    let heights: std::collections::HashMap<Handle, Option<f64>> =
        rooms_in(doc(&app)).into_iter().map(|(h, room, _)| (h, room.height)).collect();
    assert_eq!(heights[&outline], Some(3.2), "{} {heights:?}", history(&app));
    assert_eq!(heights[&label], Some(3.2));
    assert_eq!(heights[&copy_outline], None, "la copia non cambia");
    assert_eq!(heights[&copy_label], None);
}

/// Il caso del sesto rapporto: si copia la sola etichetta, la si riporta sul
/// seme dell'originale e si cambia l'altezza della copia. L'identità non è il
/// seme: l'originale non cambia, e l'ancora della copia sopravvive alla
/// riscrittura (altrimenti la copia verrebbe riunita all'originale).
#[test]
fn altezza_on_a_copied_label_moved_back_leaves_the_original_alone() {
    let mut app = fresh_app();
    load(&mut app, vec![], 6);
    let i = app.active_tab;
    let outline = app.tabs[i].scene.add_entity(fatto_part(RoomPart::Contorno, [2.0, 1.5]));
    let label = app.tabs[i].scene.add_entity(fatto_part(RoomPart::Testo, [2.0, 1.5]));
    let copy = app.tabs[i].scene.copy_entities(
        &[label],
        &crate::command::EntityTransform::Translate(glam::DVec3::new(10.0, 0.0, 0.0)),
    )[0];
    app.tabs[i].scene.transform_entities(
        &[copy],
        &crate::command::EntityTransform::Translate(glam::DVec3::new(-10.0, 0.0, 0.0)),
    );
    select(&mut app, &[copy]);
    run(&mut app, "AL_ALTEZZA S 3.2");
    let heights: std::collections::HashMap<Handle, Option<f64>> =
        rooms_in(doc(&app)).into_iter().map(|(h, room, _)| (h, room.height)).collect();
    assert_eq!(heights[&copy], Some(3.2), "{}", history(&app));
    assert_eq!(heights[&outline], None, "il contorno originale non cambia");
    assert_eq!(heights[&label], None, "l'etichetta originale non cambia");

    // Dopo la riscrittura le famiglie sono ancora due: cambiare l'altezza
    // dell'originale non tocca la copia.
    select(&mut app, &[label]);
    run(&mut app, "AL_ALTEZZA S 2.9");
    let heights: std::collections::HashMap<Handle, Option<f64>> =
        rooms_in(doc(&app)).into_iter().map(|(h, room, _)| (h, room.height)).collect();
    assert_eq!((heights[&outline], heights[&label]), (Some(2.9), Some(2.9)));
    assert_eq!(heights[&copy], Some(3.2), "la copia resta com'era");
}

// ------------------------------------------------- AL_PORTA e AL_FINESTRA

/// Parte 3, task 2: `AL_PORTA` da script. Due punti alle spalle del vano, stato
/// e altezza; la larghezza è quella del disegno, lo spessore quello delle facce
/// ai lati del vano. Il rilievo non si tocca, layer e APPID sono un passo a sé
/// e l'apertura un altro.
#[test]
fn al_porta_creates_an_aperture_from_the_command_line() {
    for form in [Form::Continua, Form::ChiusaPerMuro] {
        let mut app = fresh_app();
        load(&mut app, case_a_with_door(form, DrawingUnit::Metri), 6);
        let before = rilievo_snapshot(&app);
        let steps = undo_steps(&app);
        assert!(aperture_layer_missing(doc(&app)));

        run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E 2.1");

        let found = apertures_in(doc(&app));
        assert_eq!(found.len(), 1, "{form:?}: storia: {}", history(&app));
        let a = &found[0].aperture;
        assert_eq!(a.kind, ApertureKind::Porta, "{form:?}");
        assert_eq!(a.state, ApertureState::Esistente, "{form:?}");
        assert!((a.width() - 0.9).abs() < 1e-9, "{form:?}: {}", a.width());
        assert!((a.thickness - 0.10).abs() < 1e-9, "{form:?}: {}", a.thickness);
        assert_eq!(a.height, Some(2.1), "{form:?}");
        let entity = doc(&app).get_entity(found[0].handle).unwrap();
        assert_eq!(entity.common().layer, LAYER_APERTURE, "{form:?}");
        assert!(entity.common().extended_data.get_record(APP_APERTURA).is_some());
        assert!(!aperture_layer_missing(doc(&app)), "{form:?}");
        assert_eq!(rilievo_snapshot(&app), before, "{form:?}: il rilievo non si tocca");
        assert_eq!(doc(&app).header.insertion_units, 6);
        assert_eq!(active_command(&app), None, "{form:?}");
        assert_eq!(undo_steps(&app), steps + 2, "{form:?}: layer, poi apertura");

        // Un annullamento toglie l'apertura e lascia il layer.
        undo(&mut app);
        assert!(apertures_in(doc(&app)).is_empty(), "{form:?}");
        assert!(!aperture_layer_missing(doc(&app)), "{form:?}");
    }
}

/// `AL_FINESTRA`: stato nuovo (giallo/rosso del contorno), altezza e davanzale.
#[test]
fn al_finestra_asks_for_state_height_and_sill() {
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 6);

    run(&mut app, "AL_FINESTRA 4.05,1 4.05,1.9 N 1.4 0.9");

    let found = apertures_in(doc(&app));
    assert_eq!(found.len(), 1, "storia: {}", history(&app));
    let a = &found[0].aperture;
    assert_eq!(a.kind, ApertureKind::Finestra);
    assert_eq!(a.state, ApertureState::Nuova);
    assert_eq!((a.height, a.sill), (Some(1.4), Some(0.9)));
    assert!(!a.threshold, "una finestra non chiude il vano");
    let entity = doc(&app).get_entity(found[0].handle).unwrap();
    assert_eq!(entity.common().color, Color::from_index(ACI_ROSSO));
}

/// Senza altezza resta `n.d.`: nessun valore di ripiego.
#[test]
fn al_porta_without_a_height_keeps_it_missing() {
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 6);

    run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E");
    // L'Invio che chiude la riga risponde all'altezza.
    let found = apertures_in(doc(&app));
    assert_eq!(found.len(), 1, "storia: {}", history(&app));
    assert_eq!(found[0].aperture.height, None);
}

/// Con `INSUNITS` = 0 chiede l'unità, la salva nel record (mai in
/// `INSUNITS`) e poi rilancia il comando.
#[test]
fn al_porta_asks_for_the_unit_when_missing() {
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 0);

    run(&mut app, "AL_PORTA");
    assert_eq!(app.bim_pending.as_deref(), Some("AL_PORTA"));
    answer(&mut app, "M");
    assert_eq!(doc(&app).header.insertion_units, 0, "INSUNITS non si scrive");
    assert_eq!(record::read(doc(&app)).unit, Some(DrawingUnit::Metri));
    assert_eq!(active_command(&app), Some("AL_PORTA"), "storia: {}", history(&app));
}

/// Parte 3, task 3 (R97): con la porta il vano del rilievo non unisce più A e
/// B. `AL_LOCALE` misura 12,00 e 11,70 m² (senza la porta le due stanze
/// sarebbero una regione sola), `AL_AGGIORNA` non cambia nulla e anche i
/// locali di progetto restano due, senza una linea di soglia a mano.
#[test]
fn a_door_closes_the_survey_vano_for_the_rooms() {
    use crate::bim::quantities_rooms::{fatto_room_rows, project_room_rows};
    for form in [Form::Continua, Form::ChiusaPerMuro] {
        let mut app = fresh_app();
        load(&mut app, case_a_with_door(form, DrawingUnit::Metri), 6);
        run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E 2.1");
        assert_eq!(apertures_in(doc(&app)).len(), 1, "{form:?}: {}", history(&app));
        let before = rilievo_snapshot(&app);

        run(&mut app, "AL_LOCALE 2,1.5 A");
        run(&mut app, "AL_LOCALE 6,1.5 B");

        assert_eq!(
            labels_in(doc(&app), LAYER_LOCALI),
            ["A\\PS = 12,00 m²", "B\\PS = 11,70 m²"],
            "{form:?}: storia: {}",
            history(&app)
        );
        forget_history(&mut app);
        run(&mut app, "AL_AGGIORNA");
        assert!(
            history(&app).contains("AL_AGGIORNA: 0 locali aggiornati."),
            "{form:?}: storia: {}",
            history(&app)
        );

        let unit = DrawingUnit::Metri;
        let (fatto, _) = fatto_room_rows(doc(&app), unit, unit.tolerance(), Some(2.7));
        let (project, _) =
            project_room_rows(doc(&app), unit, unit.tolerance(), unit.tolerance(), Some(2.7), &fatto);
        let areas: Vec<f64> = project
            .iter()
            .filter_map(|row| row.row.area_m2)
            .map(|a| (a * 100.0).round() / 100.0)
            .collect();
        assert_eq!(areas, [12.0, 11.7], "{form:?}: progetto: {project:?}");
        assert_eq!(rilievo_snapshot(&app), before, "{form:?}: il rilievo non si tocca");
    }
}

// ------------------------------------------------------ AL_APERTURA_DATI

/// Parte 3, task 4: `AL_APERTURA_DATI` cambia stato, altezza, davanzale e
/// soglia delle aperture selezionate, in un solo passo di annullamento (nessuno
/// se nulla cambia); i valori si ripetono in metri; ciò che non si applica o
/// non è un'apertura si dice e non si tocca.
#[test]
fn al_apertura_dati_edits_the_selected_apertures() {
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E 2.1");
    let door = apertures_in(doc(&app))[0].handle;
    let survey = rilievo_snapshot(&app);
    let read = |app: &OpenCADStudio| apertures_in(doc(app))[0].aperture.clone();

    // Senza selezione lo dice e non chiede nulla.
    run(&mut app, "AL_APERTURA_DATI Altezza 2.2");
    assert!(history(&app).contains("AL_APERTURA_DATI: nessun oggetto selezionato."));
    assert_eq!(read(&app).height, Some(2.1));

    select(&mut app, &[door]);
    let steps = undo_steps(&app);
    forget_history(&mut app);
    run(&mut app, "AL_APERTURA_DATI Altezza 2.2");
    assert_eq!(read(&app).height, Some(2.2), "storia: {}", history(&app));
    assert!(history(&app).contains("altezza 2,20 m; 1 aperture modificate."), "{}", history(&app));
    assert_eq!(undo_steps(&app), steps + 1);

    // Lo stesso valore non cambia nulla e non apre un passo.
    forget_history(&mut app);
    run(&mut app, "AL_APERTURA_DATI Altezza 2.2");
    assert!(history(&app).contains("0 aperture modificate."), "{}", history(&app));
    assert_eq!(undo_steps(&app), steps + 1);

    // Rimuovi: l'altezza torna n.d., mai un ripiego.
    run(&mut app, "AL_APERTURA_DATI Rimuovi Altezza");
    assert_eq!(read(&app).height, None);

    // Stato nuovo: il contorno diventa rosso, il record dice nuova.
    run(&mut app, "AL_APERTURA_DATI Stato N");
    assert_eq!(read(&app).state, ApertureState::Nuova);
    let entity = doc(&app).get_entity(door).unwrap();
    assert_eq!(entity.common().color, Color::from_index(ACI_ROSSO));
    assert_eq!(entity.common().layer, LAYER_APERTURE);

    // Soglia e architrave.
    run(&mut app, "AL_APERTURA_DATI Soglia no");
    run(&mut app, "AL_APERTURA_DATI Architrave S");
    run(&mut app, "AL_APERTURA_DATI Appoggio 0.2");
    let a = read(&app);
    assert!(!a.threshold && a.lintel);
    assert_eq!(a.bearing, Some(0.2));

    // Il davanzale è delle finestre: su una porta non si applica.
    forget_history(&mut app);
    run(&mut app, "AL_APERTURA_DATI Davanzale 0.9");
    assert!(history(&app).contains("Non si applica a 1 aperture"), "{}", history(&app));
    assert_eq!(read(&app).sill, None);

    // Opzione sconosciuta e valore sbagliato: errore, niente cambia.
    let before = read(&app);
    run(&mut app, "AL_APERTURA_DATI Colore rosso");
    run(&mut app, "AL_APERTURA_DATI Altezza -1");
    assert_eq!(read(&app), before);

    assert_eq!(rilievo_snapshot(&app), survey, "il rilievo non si tocca");

    // Un solo annullamento rifà l'ultimo cambio (l'appoggio).
    undo(&mut app);
    assert_eq!(read(&app).bearing, None);
}

/// Un oggetto che non è un'apertura si ignora e si conta.
#[test]
fn al_apertura_dati_ignores_what_is_not_an_aperture() {
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E 2.1");
    let door = apertures_in(doc(&app))[0].handle;
    let wall = rilievo_snapshot(&app)[0].0;
    select(&mut app, &[door, wall]);
    forget_history(&mut app);

    run(&mut app, "AL_APERTURA_DATI Stato D");

    assert_eq!(apertures_in(doc(&app))[0].aperture.state, ApertureState::Demolita);
    assert!(
        history(&app).contains("1 oggetti non sono aperture e sono stati ignorati."),
        "{}",
        history(&app)
    );
}

// ------------------------------------------------------------- AL_TAGLIO

/// Parte 4, task 4: `AL_TAGLIO` da script. Tre punti (tracciato e lato di
/// vista) e il nome; layer e APPID sono un passo a sé, il taglio un altro; il
/// rilievo non si tocca; un nome già preso si rifiuta e non crea nulla.
#[test]
fn al_taglio_creates_a_cut_from_the_command_line() {
    use crate::bim::cut::cuts_in;
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let before = rilievo_snapshot(&app);
    let steps = undo_steps(&app);

    run(&mut app, "AL_TAGLIO 2,-1 2,4 3,1.5 A-A");

    let found = cuts_in(doc(&app));
    assert_eq!(found.len(), 1, "storia: {}", history(&app));
    let cut = &found[0].cut;
    assert_eq!(cut.name, "A-A");
    assert_eq!((cut.from, cut.to, cut.view), ([2.0, -1.0], [2.0, 4.0], [3.0, 1.5]));
    let entity = doc(&app).get_entity(found[0].handle).unwrap();
    assert_eq!(entity.common().layer, "AL-TAGLI");
    assert_eq!(rilievo_snapshot(&app), before, "il rilievo non si tocca");
    assert_eq!(active_command(&app), None);
    assert_eq!(undo_steps(&app), steps + 2, "layer, poi taglio");

    // Lo stesso nome non si riusa: il nome è rifiutato (maiuscole comprese) e
    // l'Invio con cui il runner chiude la riga prende quello proposto, B-B.
    run(&mut app, "AL_TAGLIO 5,-1 5,4 6,1.5 a-a");
    assert!(history(&app).contains("Esiste già un taglio"), "{}", history(&app));
    let names: Vec<String> = cuts_in(doc(&app)).into_iter().map(|c| c.cut.name).collect();
    assert_eq!(names, ["A-A", "B-B"], "storia: {}", history(&app));

    // Un annullamento toglie solo l'ultimo taglio.
    undo(&mut app);
    assert_eq!(cuts_in(doc(&app)).len(), 1);
}

// ----------------------------------------------------------- AL_SEZIONE

/// Parte 4, task 6: `AL_SEZIONE` da script. Il caso A con la porta, i locali,
/// l'altezza del livello e un taglio a y = 1,5: tre disegni (fatto,
/// demolizioni e costruzioni, progetto) posati a destra del modello con il
/// record `ARCHLINE_SEZIONE`; il rilievo non si tocca; rilanciarlo li sostituisce
/// dov'erano; un annullamento toglie solo l'ultima posa.
#[test]
fn al_sezione_places_three_drawings_and_replaces_them() {
    use crate::bim::section_place::{existing_anchor, sections_in};
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_ALTEZZA L 2.70");
    run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E 2.1");
    run(&mut app, "AL_LOCALE 2,1.5 A");
    run(&mut app, "AL_LOCALE 6,1.5 B");
    run(&mut app, "AL_TAGLIO -1,1.5 9,1.5 4,3 A-A");
    let survey = rilievo_snapshot(&app);
    let steps = undo_steps(&app);

    run(&mut app, "AL_SEZIONE");

    let first = sections_in(doc(&app));
    assert!(!first.is_empty(), "storia: {}", history(&app));
    let mut phases: Vec<String> = first.iter().map(|(_, _, phase)| phase.clone()).collect();
    phases.sort();
    phases.dedup();
    assert_eq!(phases, ["demolizioni-costruzioni", "fatto", "progetto"], "{}", history(&app));
    assert!(first.iter().all(|(_, cut, _)| cut == "A-A"));
    for (handle, _, _) in &first {
        assert_eq!(doc(&app).get_entity(*handle).unwrap().common().layer, "AL-SEZIONI");
    }
    assert_eq!(undo_steps(&app), steps + 2, "layer, poi sezioni");
    assert_eq!(rilievo_snapshot(&app), survey, "il rilievo non si tocca");
    let anchor = existing_anchor(doc(&app)).unwrap();
    assert!(anchor[0] > 8.3, "a destra del modello: {anchor:?}");

    // Rilanciato: le stesse entità in numero, nello stesso angolo, e un solo
    // passo nuovo; quelle di prima sono sparite.
    run(&mut app, "AL_SEZIONE");
    let second = sections_in(doc(&app));
    assert_eq!(second.len(), first.len(), "storia: {}", history(&app));
    assert!(second.iter().all(|(h, _, _)| !first.iter().any(|(old, _, _)| old == h)));
    let again = existing_anchor(doc(&app)).unwrap();
    assert!((again[0] - anchor[0]).abs() < 1e-9 && (again[1] - anchor[1]).abs() < 1e-9, "{again:?}");
    assert_eq!(undo_steps(&app), steps + 3);

    undo(&mut app);
    let restored = sections_in(doc(&app));
    assert_eq!(restored.len(), first.len());
    assert!(restored.iter().all(|(h, _, _)| first.iter().any(|(old, _, _)| old == h)));
}

/// Senza tagli lo dice e non crea nulla.
#[test]
fn al_sezione_without_cuts_says_so() {
    use crate::bim::section_place::sections_in;
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let steps = undo_steps(&app);
    run(&mut app, "AL_SEZIONE");
    assert!(history(&app).contains("nessun taglio nel disegno"), "{}", history(&app));
    assert!(sections_in(doc(&app)).is_empty());
    assert_eq!(undo_steps(&app), steps);
}

// -------------------------------------------------------- AL_PROSPETTO

/// Parte 4, task 7: `AL_PROSPETTO` da script. Il caso A con la porta, i
/// locali e l'altezza del livello: `S` dà tre prospetti (fatto, demolizioni e
/// costruzioni, progetto) posati a destra del modello; `N` ne aggiunge altri
/// senza toccare il sud; rilanciare `S` sostituisce solo quelli del sud; le
/// sezioni (`AL_SEZIONE`) e i prospetti non si sostituiscono a vicenda.
#[test]
fn al_prospetto_places_three_drawings_per_view_and_replaces_by_name() {
    use crate::bim::section_build::DrawingKind;
    use crate::bim::section_place::{drawings_in, sections_in};
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_ALTEZZA L 2.70");
    run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E 2.1");
    run(&mut app, "AL_LOCALE 2,1.5 A");
    run(&mut app, "AL_LOCALE 6,1.5 B");
    let survey = rilievo_snapshot(&app);
    let handles_of = |app: &OpenCADStudio, name: &str| -> Vec<Handle> {
        let mut found: Vec<Handle> = drawings_in(doc(app), DrawingKind::Prospetto)
            .into_iter()
            .filter(|(_, cut, _)| cut == name)
            .map(|(handle, _, _)| handle)
            .collect();
        found.sort_by_key(|h| h.value());
        found
    };

    run(&mut app, "AL_PROSPETTO S");
    let south = handles_of(&app, "Sud");
    assert!(!south.is_empty(), "storia: {}", history(&app));
    let mut phases: Vec<String> = drawings_in(doc(&app), DrawingKind::Prospetto)
        .into_iter()
        .map(|(_, _, phase)| phase)
        .collect();
    phases.sort();
    phases.dedup();
    assert_eq!(phases, ["demolizioni-costruzioni", "fatto", "progetto"]);
    assert_eq!(rilievo_snapshot(&app), survey, "il rilievo non si tocca");
    assert!(sections_in(doc(&app)).is_empty(), "un prospetto non è una sezione");

    run(&mut app, "AL_PROSPETTO N");
    let north = handles_of(&app, "Nord");
    assert!(!north.is_empty());
    assert_eq!(handles_of(&app, "Sud"), south, "il sud non si tocca");

    run(&mut app, "AL_PROSPETTO S");
    let south_again = handles_of(&app, "Sud");
    assert_eq!(south_again.len(), south.len());
    assert!(south_again.iter().all(|h| !south.contains(h)), "sostituito");
    assert_eq!(handles_of(&app, "Nord"), north, "il nord non si tocca");

    // Una sezione non cancella i prospetti, né il contrario.
    run(&mut app, "AL_TAGLIO -1,1.5 9,1.5 4,3 A-A");
    run(&mut app, "AL_SEZIONE");
    assert!(!sections_in(doc(&app)).is_empty(), "storia: {}", history(&app));
    assert_eq!(handles_of(&app, "Sud"), south_again);
    assert_eq!(handles_of(&app, "Nord"), north);

    // Direzione sconosciuta: errore, niente cambia.
    dispatch_line(&mut app, "AL_PROSPETTO nordest");
    assert!(history(&app).contains("direzione \"nordest\" sconosciuta"), "{}", history(&app));
    assert_eq!(handles_of(&app, "Sud"), south_again);

    // Un nome proprio e un angolo, digitati sulla riga di comando (il runner degli
    // script passa le parole una a una alla scelta Nord/Sud/Est/Ovest).
    dispatch_line(&mut app, "AL_PROSPETTO 180 Fronte strada");
    assert!(!handles_of(&app, "Fronte strada").is_empty(), "storia: {}", history(&app));

    // Revisione del 2026-11-05: a 45° prima non si disegnava nulla. Ora per
    // fase due facciate scorciate, la linea di terra, titolo e limiti.
    run(&mut app, "AL_PROSPETTO 45");
    let oblique = handles_of(&app, "45°");
    assert_eq!(oblique.len(), 3 * 5, "storia: {}", history(&app));
}

// ------------------------------------------------------- AL_MODELLO3D

/// Parte 5, task 6: `AL_MODELLO3D` da script. Il caso A con la porta, i locali
/// e l'altezza del livello: le `3DFACE` delle due fasi sui loro layer, a
/// destra del modello; le cinque viste con nome; il rilievo non si tocca;
/// rilanciato sostituisce dov'era; un annullamento toglie solo l'ultima posa.
#[test]
fn al_modello3d_places_both_models_and_saves_the_views() {
    use crate::bim::model3d_place::{existing_anchor, models_in, ModelPhase};
    use crate::bim::model3d_views::names;
    let mut app = fresh_app();
    load(&mut app, case_a_with_door(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_ALTEZZA L 2.70");
    run(&mut app, "AL_PORTA 4.05,1 4.05,1.9 E 2.1");
    run(&mut app, "AL_LOCALE 2,1.5 A");
    run(&mut app, "AL_LOCALE 6,1.5 B");
    let survey = rilievo_snapshot(&app);
    let steps = undo_steps(&app);
    let camera = app.tabs[app.active_tab].scene.current_as_named_view("prima");

    run(&mut app, "AL_MODELLO3D");

    let first = models_in(doc(&app));
    assert!(!first.is_empty(), "storia: {}", history(&app));
    for phase in [ModelPhase::Fatto, ModelPhase::Progetto] {
        let of_phase: Vec<_> = first.iter().filter(|(_, p)| *p == phase).collect();
        assert!(!of_phase.is_empty(), "{phase:?}");
        for (handle, _) in of_phase {
            assert_eq!(doc(&app).get_entity(*handle).unwrap().common().layer, phase.layer());
        }
    }
    assert_eq!(undo_steps(&app), steps + 2, "layer, poi modelli");
    assert_eq!(rilievo_snapshot(&app), survey, "il rilievo non si tocca");
    let anchor = existing_anchor(doc(&app)).unwrap();
    assert!(anchor[0] > 8.3, "a destra del modello: {anchor:?}");
    for name in names() {
        let view = doc(&app).views.get(name).unwrap_or_else(|| panic!("vista {name}"));
        assert!(view.target.x > anchor[0], "{name}: punta sui modelli posati");
    }
    assert!(history(&app).contains("viste con nome"), "{}", history(&app));
    // La camera non cambia.
    let now = app.tabs[app.active_tab].scene.current_as_named_view("dopo");
    assert_eq!(
        (now.target.x, now.target.y, now.direction.z),
        (camera.target.x, camera.target.y, camera.direction.z)
    );

    run(&mut app, "AL_MODELLO3D");
    let second = models_in(doc(&app));
    assert_eq!(second.len(), first.len(), "storia: {}", history(&app));
    assert!(second.iter().all(|(h, _)| !first.iter().any(|(old, _)| old == h)));
    let again = existing_anchor(doc(&app)).unwrap();
    assert!((again[0] - anchor[0]).abs() < 1e-9 && (again[1] - anchor[1]).abs() < 1e-9);
    assert_eq!(undo_steps(&app), steps + 3);
    assert_eq!(doc(&app).views.iter().count(), 5, "le viste si sostituiscono");

    undo(&mut app);
    let restored = models_in(doc(&app));
    assert_eq!(restored.len(), first.len());
    assert!(restored.iter().all(|(h, _)| first.iter().any(|(old, _)| old == h)));

    // Annullata anche la prima posa: niente facce e niente viste.
    undo(&mut app);
    assert!(models_in(doc(&app)).is_empty());
    assert_eq!(doc(&app).views.iter().count(), 0, "le viste fanno parte del passo");
}

/// Senza altezze non c'è nulla da estrudere: lo dice e non crea nulla, né
/// facce, né layer, né viste, né passi.
#[test]
fn al_modello3d_without_heights_says_so() {
    use crate::bim::model3d_place::{missing_layers, models_in};
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_LOCALE 2,1.5 A");
    let steps = undo_steps(&app);
    run(&mut app, "AL_MODELLO3D");
    assert!(history(&app).contains("niente da estrudere"), "{}", history(&app));
    assert!(models_in(doc(&app)).is_empty());
    assert!(missing_layers(doc(&app)));
    assert_eq!(doc(&app).views.iter().count(), 0);
    assert_eq!(undo_steps(&app), steps);
}

// ---------------------------------------------------- AL_STRATIGRAFIA

/// Parte 6, task 3: `AL_STRATIGRAFIA Nuova/Elenco/Rimuovi` da script. La riga
/// intera arriva al comando (materiali con spazi); il record si scrive in un
/// passo a sé; un nome già usato o strati sbagliati non cambiano nulla.
#[test]
fn al_stratigrafia_creates_lists_and_removes() {
    use crate::bim::strata::{read_all, Kind};
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let steps = undo_steps(&app);

    run(
        &mut app,
        "AL_STRATIGRAFIA Nuova T12 Parete Intonaco di calce 0.015; Laterizio forato 0.09; Intonaco di calce 0.015",
    );
    let all = read_all(doc(&app));
    assert_eq!(all.len(), 1, "storia: {}", history(&app));
    assert_eq!(all[0].kind, Kind::Parete);
    assert_eq!(all[0].layers[1].material, "Laterizio forato");
    assert!(history(&app).contains("totale 12,0 cm"), "{}", history(&app));
    assert_eq!(undo_steps(&app), steps + 1);

    run(&mut app, "AL_STRATIGRAFIA Nuova t12 Solaio Ceramica 0.01");
    assert!(history(&app).contains("c'è già"), "{}", history(&app));
    run(&mut app, "AL_STRATIGRAFIA Nuova P1 Solaio Ceramica zero");
    assert!(history(&app).contains("non è un numero"), "{}", history(&app));
    run(&mut app, "AL_STRATIGRAFIA Nuova P2 Tetto Coppi 0.02");
    assert!(history(&app).contains("Parete o Solaio"), "{}", history(&app));
    assert_eq!(read_all(doc(&app)).len(), 1);
    assert_eq!(undo_steps(&app), steps + 1);

    run(&mut app, "AL_STRATIGRAFIA Elenco");
    assert!(history(&app).contains("«T12» (parete), 12,0 cm"), "{}", history(&app));

    run(&mut app, "AL_STRATIGRAFIA Rimuovi T12");
    assert!(read_all(doc(&app)).is_empty());
    assert_eq!(undo_steps(&app), steps + 2);
    undo(&mut app);
    assert_eq!(read_all(doc(&app)).len(), 1, "l'annullamento la riporta");
}

/// Parte 6, task 4: `Assegna` e `Togli` per punto e per selezione. Una parete
/// va sulla zona nuova, un solaio sul seme del locale di progetto; il tipo
/// sbagliato si salta; un passo di annullamento per assegnazione.
#[test]
fn al_stratigrafia_assigns_by_point_and_selection() {
    use crate::bim::strata_assign::{assignments_in, Element};
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_NUOVO 2,0 2,3 0.12");
    run(&mut app, "AL_LOCALE F 6,1.5 Studio");
    run(&mut app, "AL_STRATIGRAFIA Nuova T12 Parete Intonaco 0.015; Laterizio forato 0.09; Intonaco 0.015");
    run(&mut app, "AL_STRATIGRAFIA Nuova P1 Solaio Ceramica 0.01; Massetto 0.05");
    let steps = undo_steps(&app);

    run(&mut app, "AL_STRATIGRAFIA Assegna T12 2.0,1.5");
    run(&mut app, "AL_STRATIGRAFIA Assegna P1 6,1.5");
    let mut found = assignments_in(doc(&app));
    found.sort_by_key(|(_, _, name)| name.clone());
    let summary: Vec<(Option<Element>, String)> =
        found.iter().map(|(_, e, n)| (*e, n.clone())).collect();
    assert_eq!(
        summary,
        [
            (Some(Element::ProjectRoom), "P1".to_string()),
            (Some(Element::NewWall), "T12".to_string())
        ],
        "storia: {}",
        history(&app)
    );
    assert_eq!(undo_steps(&app), steps + 2);

    // Il tipo sbagliato: un solaio sulla muratura nuova si salta.
    run(&mut app, "AL_STRATIGRAFIA Assegna P1 2.0,1.5");
    assert!(history(&app).contains("tipo sbagliato"), "{}", history(&app));
    assert_eq!(undo_steps(&app), steps + 2, "nessun passo");

    // Per selezione: Togli sulla zona selezionata.
    let wall = found.iter().find(|(_, e, _)| *e == Some(Element::NewWall)).unwrap().0;
    select(&mut app, &[wall]);
    run(&mut app, "AL_STRATIGRAFIA Togli");
    assert_eq!(assignments_in(doc(&app)).len(), 1, "{}", history(&app));
    undo(&mut app);
    assert_eq!(assignments_in(doc(&app)).len(), 2);

    // Un punto fuori da tutto.
    run(&mut app, "AL_STRATIGRAFIA Assegna T12 -50,-50");
    assert!(history(&app).contains("nel punto non c'è"), "{}", history(&app));
}

// ----------------------------------------------------- AL_PARTICOLARE

/// Parte 6, task 6: `AL_PARTICOLARE` da script. Senza stratigrafie lo dice e
/// non cambia nulla; con due posa i loro particolari a destra del modello
/// (layer, poi particolari); rilanciato sostituisce dov'era; il rilievo non si
/// tocca.
#[test]
fn al_particolare_places_and_replaces_the_details() {
    use crate::bim::detail::{details_in, existing_anchor, missing_layer};
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    let steps = undo_steps(&app);
    run(&mut app, "AL_PARTICOLARE");
    assert!(history(&app).contains("nessuna stratigrafia"), "{}", history(&app));
    assert_eq!(undo_steps(&app), steps);
    assert!(missing_layer(doc(&app)));

    run(&mut app, "AL_STRATIGRAFIA Nuova T12 Parete Intonaco 0.015; Laterizio forato 0.09; Intonaco 0.015");
    run(&mut app, "AL_STRATIGRAFIA Nuova P1 Solaio Ceramica 0.01; Massetto 0.05");
    let survey = rilievo_snapshot(&app);
    let steps = undo_steps(&app);
    run(&mut app, "AL_PARTICOLARE");
    let first = details_in(doc(&app));
    // T12: 3 bande, 3 richiami, 3 testi, titolo; P1: 2+2+2+1.
    assert_eq!(first.len(), 10 + 7, "storia: {}", history(&app));
    assert_eq!(undo_steps(&app), steps + 2, "layer, poi particolari");
    assert_eq!(rilievo_snapshot(&app), survey);
    let anchor = existing_anchor(doc(&app)).unwrap();
    assert!(anchor[0] > 8.3, "a destra del modello: {anchor:?}");

    run(&mut app, "AL_PARTICOLARE");
    let second = details_in(doc(&app));
    assert_eq!(second.len(), first.len());
    assert!(second.iter().all(|(h, _)| !first.iter().any(|(old, _)| old == h)));
    let again = existing_anchor(doc(&app)).unwrap();
    assert!((again[0] - anchor[0]).abs() < 1e-9 && (again[1] - anchor[1]).abs() < 1e-9);
    assert_eq!(undo_steps(&app), steps + 3);
}

// ------------------------------------------------- strati nell'abaco

/// Parte 6, task 7: le righe di strato. Il tramezzo nuovo N1 (asse 3,00 m,
/// spessore 0,12, H 2,70) con T12 dà tre righe da 3,00 × 2,70 = 8,10 m²; il
/// locale di progetto «Studio» (11,70 m²) con P1 due righe da 11,70 m²; nessun
/// avviso sugli strati. Il CSV ha le cinque righe con i fattori dell'elemento.
#[test]
fn strata_rows_carry_the_quantity_of_their_element() {
    use crate::bim::abaco::{compute_abaco, to_csv, AbacoOptions};
    use crate::bim::abaco_render::{render_tables, TableKind};
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_ALTEZZA L 2.70");
    run(&mut app, "AL_NUOVO 2,0 2,3 0.12");
    run(&mut app, "AL_LOCALE F 6,1.5 Studio");
    run(&mut app, "AL_STRATIGRAFIA Nuova T12 Parete Intonaco 0.015; Laterizio forato 0.09; Intonaco 0.015");
    run(&mut app, "AL_STRATIGRAFIA Nuova P1 Solaio Ceramica 0.01; Massetto 0.05");
    run(&mut app, "AL_STRATIGRAFIA Assegna T12 2.0,1.5");
    run(&mut app, "AL_STRATIGRAFIA Assegna P1 6,1.5");
    let opts = AbacoOptions {
        unit: DrawingUnit::Metri,
        tol: 1e-6,
        room_tol: 1e-6,
    };
    let abaco = compute_abaco(doc(&app), &opts);
    let rows = &abaco.strati.rows;
    let codes: Vec<&str> = rows.iter().map(|r| r.code.as_str()).collect();
    assert_eq!(codes, ["N1-S1", "N1-S2", "N1-S3", "LP1-S1", "LP1-S2"], "{}", history(&app));
    for row in &rows[..3] {
        assert!((row.area_m2.unwrap() - 8.10).abs() < 1e-9, "{row:?}");
    }
    assert!((rows[1].volume_m3.unwrap() - 8.10 * 0.09).abs() < 1e-9);
    for row in &rows[3..] {
        assert!((row.area_m2.unwrap() - 11.70).abs() < 1e-9, "{row:?}");
    }
    assert!(abaco.strati.notices.is_empty(), "{:?}", abaco.strati.notices);
    let table = render_tables(&abaco)
        .into_iter()
        .find(|t| t.kind == TableKind::Strati)
        .expect("tabella Stratigrafie");
    assert_eq!(table.rows.len(), 5);
    // Totali per materiale: Intonaco (2 righe), Laterizio forato, Ceramica, Massetto.
    assert_eq!(table.totals.len(), 4);
    assert_eq!(table.totals[0][5].text, "16,20");
    let csv = to_csv(&abaco);
    let strata: Vec<&str> = csv.lines().filter(|l| l.starts_with("strato ")).collect();
    assert_eq!(strata.len(), 5, "{csv}");
    assert!(
        strata[1].starts_with("strato parete;N1-S2;Laterizio forato;1,0000;3,0000;;2,7000;no;8,1000;m²;"),
        "{}",
        strata[1]
    );
    assert!(strata[3].starts_with("strato solaio;LP1-S1;Ceramica;1,0000;11,7000;;;no;11,7000;m²;"), "{}", strata[3]);
    assert!(strata[1].contains("sp. 9,0 cm"));
}

/// Una parete con strati che non sommano lo spessore della muratura: avviso,
/// righe comunque; una stratigrafia rimossa: avviso, nessuna riga.
#[test]
fn strata_warn_on_a_wrong_sum_and_on_a_missing_stratigraphy() {
    use crate::bim::abaco::{compute_abaco, AbacoOptions};
    use crate::bim::report::Notice;
    let mut app = fresh_app();
    load(&mut app, case_a(Form::Continua, DrawingUnit::Metri), 6);
    run(&mut app, "AL_ALTEZZA L 2.70");
    run(&mut app, "AL_NUOVO 2,0 2,3 0.12");
    run(&mut app, "AL_STRATIGRAFIA Nuova T14 Parete Intonaco 0.015; Laterizio forato 0.10; Intonaco 0.015");
    run(&mut app, "AL_STRATIGRAFIA Assegna T14 2.0,1.5");
    let opts = AbacoOptions {
        unit: DrawingUnit::Metri,
        tol: 1e-6,
        room_tol: 1e-6,
    };
    let abaco = compute_abaco(doc(&app), &opts);
    assert_eq!(abaco.strati.rows.len(), 3);
    assert!(
        abaco.strati.notices.iter().any(|n| matches!(n, Notice::StratigrafiaDiversa { sum_cm, thickness_cm, .. }
            if sum_cm == "13,0" && thickness_cm == "12,0")),
        "{:?}",
        abaco.strati.notices
    );
    run(&mut app, "AL_STRATIGRAFIA Rimuovi T14");
    let abaco = compute_abaco(doc(&app), &opts);
    assert!(abaco.strati.rows.is_empty());
    assert!(abaco
        .notices
        .iter()
        .any(|n| matches!(n, Notice::StratigrafiaMancante { what, .. } if what == "N1")));
}
