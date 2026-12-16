//! Monnaies, bourses et étals : réglages du MJ, et affaires conclues par le MJ
//! ou par un joueur. Un joueur n'a pas besoin de permission particulière : il
//! traite pour ses personnages, aux étals ouverts des PNJ qu'il connaît.

use std::collections::{HashMap, HashSet};

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use jdr_core::inventory::{QUANTITY_MAX, describe_item_effects};
use jdr_core::{
    CampaignId, ChangeAction, Character, CharacterId, Coinage, CurrenciesDraft, ItemRules,
    MembershipStatus, Purse, Stall, StallSettings, StockDraft, StockId, User,
};
use jdr_db::{DbError, NewChange, Receipt, StoredImage, TradeError, TradeResult, Trader};
use jdr_shared::{
    BuyItem, Empty, GiveCoins, MarketView, PlayerMarket, ReleaseItem, ReserveItem, SellItem,
    StallHold, StallLineView, StallView, StockQuantity,
};
use rand::RngExt;

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::characters::{CHARACTER_NOT_FOUND, campaign_character};
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player};
use crate::error::{AppError, field_error};

const STALL_NOT_FOUND: &str = "Cet étal n'existe pas, ou n'est plus ouvert.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/market", get(get_market))
        .route("/campaigns/{id}/market/currencies", put(set_currencies))
        .route("/campaigns/{id}/market/purses/{character}", put(set_purse))
        .route("/campaigns/{id}/market/give", post(give_coins))
        .route("/campaigns/{id}/market/restock", post(restock_all))
        .route(
            "/campaigns/{id}/market/stalls/{merchant}",
            put(set_stall).delete(delete_stall),
        )
        .route(
            "/campaigns/{id}/market/stalls/{merchant}/restock",
            post(restock),
        )
        .route(
            "/campaigns/{id}/market/stalls/{merchant}/stock",
            post(add_stock),
        )
        .route(
            "/campaigns/{id}/market/stalls/{merchant}/stock/{line}",
            put(set_stock).delete(remove_stock),
        )
        .route("/campaigns/{id}/market/stalls/{merchant}/buy", post(gm_buy))
        .route(
            "/campaigns/{id}/market/stalls/{merchant}/sell",
            post(gm_sell),
        )
        .route(
            "/campaigns/{id}/market/stalls/{merchant}/reserve",
            post(gm_reserve),
        )
        .route(
            "/campaigns/{id}/market/stalls/{merchant}/release",
            post(gm_release),
        )
        .route("/player/campaigns/{id}/market", get(get_player_market))
        .route(
            "/player/campaigns/{id}/market/stalls/{merchant}/buy",
            post(player_buy),
        )
        .route(
            "/player/campaigns/{id}/market/stalls/{merchant}/sell",
            post(player_sell),
        )
        .route(
            "/player/campaigns/{id}/market/stalls/{merchant}/reserve",
            post(player_reserve),
        )
        .route(
            "/player/campaigns/{id}/market/stalls/{merchant}/release",
            post(player_release),
        )
}

async fn market_view(state: &AppState, campaign: CampaignId) -> ApiResult<ApiJson<MarketView>> {
    Ok(ApiJson(MarketView {
        currencies: state.db.currencies(campaign).await?,
        currency_usage: state.db.currency_usage(campaign).await?,
        purses: state.db.purses(campaign).await?,
        stalls: state.db.stalls(campaign).await?,
    }))
}

/// Ce qu'un joueur voit du commerce. Un lot sans prix n'est pas en vente : il
/// n'est pas montré.
async fn player_market(
    state: &AppState,
    campaign: CampaignId,
    player: &User,
) -> ApiResult<PlayerMarket> {
    let currencies = state.db.currencies(campaign).await?;
    let characters: HashMap<CharacterId, Character> = state
        .db
        .characters(campaign)
        .await?
        .into_iter()
        .map(|entry| (entry.character.id, entry.character))
        .collect();
    let mine: HashSet<CharacterId> = characters
        .values()
        .filter(|character| character.owner == Some(player.id))
        .map(|character| character.id)
        .collect();
    let mut purses = state.db.purses(campaign).await?;
    purses.retain(|character, _| mine.contains(character));
    let book = state.db.rule_book(campaign).await?;
    let rules = book.item_rules();
    let coinage = Coinage::of(&currencies);
    let mut stalls = Vec::new();
    for stall in state.db.stalls(campaign).await? {
        let Some(merchant) = characters
            .get(&stall.character)
            .filter(|merchant| stall.settings.open && merchant.role.shown_as_npc())
        else {
            continue;
        };
        let lines = stall.stock.iter().filter_map(|line| {
            let coinage = coinage.as_ref()?;
            let item = rules.resolve(line.into())?;
            let price = stall.settings.sale_price(coinage, &item)?;
            Some(StallLineView {
                id: line.id,
                rarity: rules.rarity(item.rarity).map(Into::into),
                quality: line
                    .quality
                    .and_then(|id| rules.quality(id))
                    .map(Into::into),
                effects: describe_item_effects(&item, &book.sheet.stats, &book.abilities, false),
                item: item.for_players(),
                quantity: line.quantity,
                price,
                deposit: stall.settings.deposit(coinage, price),
                hold: match line.reserved {
                    None => StallHold::Free,
                    Some(hold) if mine.contains(&hold.character) => StallHold::Mine {
                        character: hold.character,
                        deposit: hold.deposit,
                    },
                    Some(_) => StallHold::Other,
                },
            })
        });
        stalls.push(StallView {
            merchant: merchant.id,
            name: merchant.name.clone(),
            concept: merchant.concept.clone(),
            portrait: merchant.portrait,
            lines: lines.collect(),
            buyback: stall.settings.buyback(),
            reserves: stall.settings.reserves,
        });
    }
    Ok(PlayerMarket {
        currencies,
        purses,
        stalls,
    })
}

/// Les illustrations des objets en vente se voient depuis l'étal.
pub(crate) async fn player_sees_stall_image(
    state: &AppState,
    image: &StoredImage,
    player: &User,
) -> ApiResult<bool> {
    if state.db.membership(image.campaign_id, player.id).await? != Some(MembershipStatus::Approved)
    {
        return Ok(false);
    }
    let market = player_market(state, image.campaign_id, player).await?;
    Ok(market.images().any(|shown| shown == image.id))
}

fn refused(error: TradeError) -> AppError {
    match error {
        TradeError::Refused(refusal) => AppError::Conflict(refusal.to_string()),
        TradeError::Db(error) => AppError::from_db(error, STALL_NOT_FOUND),
    }
}

/// Le marchand désigné dans l'adresse.
fn merchant_id(raw: &str) -> ApiResult<CharacterId> {
    raw.parse().map_err(|_| AppError::NotFound(STALL_NOT_FOUND))
}

fn line_id(raw: &str) -> ApiResult<StockId> {
    raw.parse()
        .map_err(|_| AppError::NotFound("Cet objet n'est plus sur l'étal."))
}

async fn record(
    state: &AppState,
    campaign: CampaignId,
    actor: &User,
    action: ChangeAction,
    (subject, detail): (&str, &str),
) {
    state
        .record(NewChange::in_campaign(campaign, actor, action, subject).with_detail(detail))
        .await;
}

async fn get_market(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    market_view(&state, id).await
}

async fn get_player_market(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<PlayerMarket>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    Ok(ApiJson(player_market(&state, campaign.id, &player).await?))
}

async fn set_currencies(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<CurrenciesDraft>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    let currencies = state.db.set_currencies(id, &draft).await?;
    let names: Vec<&str> = currencies.iter().map(|c| c.name.as_str()).collect();
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    let action = ChangeAction::CurrenciesChanged;
    record(&state, id, &gm, action, (&campaign.name, &names.join(", "))).await;
    market_view(&state, id).await
}

async fn set_purse(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(purse): ApiJson<Purse>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let currencies = state.db.currencies(id).await?;
    let purse = purse.checked(&currencies)?;
    state
        .db
        .set_purse(id, character.id, &purse)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    let mut detail = purse.describe(&currencies);
    if detail.is_empty() {
        detail = "vide".into();
    }
    let action = ChangeAction::PurseChanged;
    record(&state, id, &gm, action, (&character.name, &detail)).await;
    market_view(&state, id).await
}

async fn give_coins(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(gift): ApiJson<GiveCoins>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let currencies = state.db.currencies(id).await?;
    let coins = gift.coins.checked(&currencies)?;
    if coins.is_empty() {
        return Err(field_error("coins", "Indiquez ce que chacun reçoit."));
    }
    let wanted: HashSet<CharacterId> = gift.characters.iter().copied().collect();
    let names: Vec<String> = state
        .db
        .characters(id)
        .await?
        .into_iter()
        .filter(|entry| wanted.contains(&entry.character.id))
        .map(|entry| entry.character.name)
        .collect();
    if names.is_empty() {
        return Err(field_error(
            "characters",
            "Choisissez au moins un personnage.",
        ));
    }
    state
        .db
        .give_coins(id, &gift.characters, &coins)
        .await
        .map_err(|error| match error {
            TradeError::Refused(refusal) => AppError::Conflict(refusal.to_string()),
            TradeError::Db(error) => AppError::from_db(error, CHARACTER_NOT_FOUND),
        })?;
    let mut detail = coins.describe(&currencies);
    if names.len() > 1 {
        detail.push_str(" chacun");
    }
    let action = ChangeAction::CoinsGiven;
    record(&state, id, &gm, action, (&names.join(", "), &detail)).await;
    market_view(&state, id).await
}

async fn set_stall(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, merchant)): Path<(String, String)>,
    ApiJson(settings): ApiJson<StallSettings>,
) -> ApiResult<ApiJson<MarketView>> {
    const NOT_NPC: &str = "Un personnage joueur ne tient pas d'étal : choisissez un PNJ.";
    let id = owned_campaign(&state, &gm, &id).await?;
    let merchant = campaign_character(&state, id, &merchant).await?;
    let items = state.db.items(id).await?;
    let rarities = state.db.rarities(id).await?;
    let settings = settings.checked(ItemRules {
        items: &items,
        rarities: &rarities,
        qualities: &[],
    })?;
    let stall = state
        .db
        .set_stall(id, merchant.id, &settings)
        .await
        .map_err(|e| AppError::from_db(e, NOT_NPC))?;
    let detail = if stall.settings.open {
        "ouvert"
    } else {
        "fermé"
    };
    let action = ChangeAction::StallChanged;
    record(&state, id, &gm, action, (&merchant.name, detail)).await;
    market_view(&state, id).await
}

async fn delete_stall(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, merchant)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let merchant = campaign_character(&state, id, &merchant).await?;
    state
        .db
        .delete_stall(id, merchant.id)
        .await
        .map_err(|e| AppError::from_db(e, STALL_NOT_FOUND))?;
    let action = ChangeAction::StallRemoved;
    record(&state, id, &gm, action, (&merchant.name, "")).await;
    market_view(&state, id).await
}

/// Un nombre au hasard, de 0 à `n` − 1.
fn pick(n: u32) -> u32 {
    rand::rng().random_range(0..n.max(1))
}

/// « 5 lots ».
fn lots(stall: &Stall) -> String {
    match stall.stock.len() {
        0 => "aucun lot".into(),
        1 => "1 lot".into(),
        n => format!("{n} lots"),
    }
}

async fn restock(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, merchant)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let merchant = campaign_character(&state, id, &merchant).await?;
    let stall = state
        .db
        .restock(id, merchant.id, &mut pick)
        .await
        .map_err(|e| AppError::from_db(e, STALL_NOT_FOUND))?;
    let action = ChangeAction::StallRestocked;
    record(&state, id, &gm, action, (&merchant.name, &lots(&stall))).await;
    market_view(&state, id).await
}

/// Renouvelle d'un coup tous les étals qui ont un catalogue (nouveau jour,
/// nouvelle semaine). Les autres, garnis à la main, gardent leur stock.
async fn restock_all(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let mut count = 0;
    for stall in state.db.stalls(id).await? {
        if stall.settings.offers.is_empty() {
            continue;
        }
        match state.db.restock(id, stall.character, &mut pick).await {
            Ok(_) => count += 1,
            // Retiré entre-temps.
            Err(DbError::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
    }
    let detail = match count {
        0 => {
            return Err(AppError::Conflict(
                "Aucun étal n'a de catalogue où piocher.".into(),
            ));
        }
        1 => "1 étal".to_owned(),
        n => format!("{n} étals"),
    };
    let action = ChangeAction::StallRestocked;
    record(&state, id, &gm, action, ("tous les marchands", &detail)).await;
    market_view(&state, id).await
}

async fn add_stock(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, merchant)): Path<(String, String)>,
    ApiJson(draft): ApiJson<StockDraft>,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let merchant = campaign_character(&state, id, &merchant).await?;
    let items = state.db.items(id).await?;
    let rarities = state.db.rarities(id).await?;
    let qualities = state.db.item_qualities(id).await?;
    let draft = draft.checked(ItemRules {
        items: &items,
        rarities: &rarities,
        qualities: &qualities,
    })?;
    let goods = state
        .db
        .add_stock(id, merchant.id, &draft)
        .await
        .map_err(refused)?;
    let detail = format!("mis en vente : {goods}");
    let action = ChangeAction::StallChanged;
    record(&state, id, &gm, action, (&merchant.name, &detail)).await;
    market_view(&state, id).await
}

async fn change_stock(
    state: &AppState,
    gm: &User,
    (id, merchant, line): (String, String, String),
    quantity: u32,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(state, gm, &id).await?;
    let merchant = campaign_character(state, id, &merchant).await?;
    let goods = state
        .db
        .set_stock_quantity(id, merchant.id, line_id(&line)?, quantity)
        .await
        .map_err(refused)?;
    let detail = if quantity == 0 {
        format!("retiré de la vente : {goods}")
    } else {
        format!("en vente : {goods}")
    };
    let action = ChangeAction::StallChanged;
    record(state, id, gm, action, (&merchant.name, &detail)).await;
    market_view(state, id).await
}

async fn set_stock(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(path): Path<(String, String, String)>,
    ApiJson(StockQuantity { quantity }): ApiJson<StockQuantity>,
) -> ApiResult<ApiJson<MarketView>> {
    if !(1..=QUANTITY_MAX).contains(&quantity) {
        return Err(field_error("quantity", "De 1 à 1 000 000 exemplaires."));
    }
    change_stock(&state, &gm, path, quantity).await
}

async fn remove_stock(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(path): Path<(String, String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MarketView>> {
    change_stock(&state, &gm, path, 0).await
}

/// Une affaire demandée à un étal.
enum Deal {
    Buy(BuyItem),
    Sell(SellItem),
    Reserve(ReserveItem),
    Release(ReleaseItem),
}

/// Conclut une affaire et la note dans l'historique.
async fn conclude(
    state: &AppState,
    campaign: CampaignId,
    merchant: &str,
    trader: Trader,
    actor: &User,
    deal: Deal,
) -> ApiResult<()> {
    let merchant = merchant_id(merchant)?;
    let db = &state.db;
    let (action, receipt): (_, TradeResult<Receipt>) = match &deal {
        Deal::Buy(deal) => {
            let goods = (deal.line, deal.quantity);
            let receipt =
                db.buy_from_stall(campaign, merchant, trader, deal.character, goods, deal.seen);
            (ChangeAction::ItemBought, receipt.await)
        }
        Deal::Sell(deal) => {
            let goods = (deal.entry, deal.quantity);
            let receipt =
                db.sell_to_stall(campaign, merchant, trader, deal.character, goods, deal.seen);
            (ChangeAction::ItemSold, receipt.await)
        }
        Deal::Reserve(deal) => {
            let goods = (deal.line, deal.free);
            let receipt =
                db.reserve_in_stall(campaign, merchant, trader, deal.character, goods, deal.seen);
            (ChangeAction::ItemReserved, receipt.await)
        }
        Deal::Release(deal) => {
            let receipt = db.release_in_stall(campaign, merchant, trader, deal.line);
            (ChangeAction::ReservationReleased, receipt.await)
        }
    };
    let Receipt {
        merchant,
        character,
        goods,
        amount,
    } = receipt.map_err(refused)?;
    let detail = match (&deal, amount.as_str()) {
        (Deal::Buy(_) | Deal::Sell(_), _) => format!("{character} : {goods} pour {amount}"),
        (_, "") => format!("{character} : {goods}"),
        (Deal::Reserve(_), _) => format!("{character} : {goods}, acompte de {amount}"),
        (Deal::Release(_), _) => format!("{character} : {goods}, acompte de {amount} rendu"),
    };
    record(state, campaign, actor, action, (&merchant, &detail)).await;
    Ok(())
}

async fn gm_deal(
    state: AppState,
    gm: User,
    (id, merchant): (String, String),
    deal: Deal,
) -> ApiResult<ApiJson<MarketView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    conclude(&state, id, &merchant, Trader::GameMaster, &gm, deal).await?;
    market_view(&state, id).await
}

async fn player_deal(
    state: AppState,
    player: User,
    (id, merchant): (String, String),
    deal: Deal,
) -> ApiResult<ApiJson<PlayerMarket>> {
    let id = approved_campaign(&state, &player, &id).await?.id;
    let trader = Trader::Player(player.id);
    conclude(&state, id, &merchant, trader, &player, deal).await?;
    Ok(ApiJson(player_market(&state, id, &player).await?))
}

/// Les mêmes affaires, par le MJ ou par un joueur.
macro_rules! deals {
    ($($gm:ident, $player:ident: $deal:ident($body:ty);)*) => {$(
        async fn $gm(
            State(state): State<AppState>,
            Gm(gm): Gm,
            Path(path): Path<(String, String)>,
            ApiJson(deal): ApiJson<$body>,
        ) -> ApiResult<ApiJson<MarketView>> {
            gm_deal(state, gm, path, Deal::$deal(deal)).await
        }

        async fn $player(
            State(state): State<AppState>,
            Player(player): Player,
            Path(path): Path<(String, String)>,
            ApiJson(deal): ApiJson<$body>,
        ) -> ApiResult<ApiJson<PlayerMarket>> {
            player_deal(state, player, path, Deal::$deal(deal)).await
        }
    )*};
}

deals! {
    gm_buy, player_buy: Buy(BuyItem);
    gm_sell, player_sell: Sell(SellItem);
    gm_reserve, player_reserve: Reserve(ReserveItem);
    gm_release, player_release: Release(ReleaseItem);
}
