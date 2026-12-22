//! Typed actions accepted by the shared command editor.

/// Maximum number of edits accepted in one atomic command batch.
pub const MAX_EDIT_ACTIONS: usize = 256;

use ag_iso_stack::object_pool::{object_attributes::Event, ObjectType};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Error returned while decoding or applying an atomic edit batch.
#[derive(Debug, Clone)]
pub struct EditBatchError {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for EditBatchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for EditBatchError {}

/// Decode and apply a batch using the normal transactional project editor.
/// `args` has the shape `{ "actions": [...], "check": false }`. Check-only
/// batches validate their candidate but leave the project and history unchanged.
pub fn execute_batch(
    project: &mut crate::EditorProject,
    args: Value,
) -> Result<Value, EditBatchError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct BatchArgs {
        actions: Vec<EditAction>,
        #[serde(default)]
        check: bool,
    }

    let args: BatchArgs = serde_json::from_value(args).map_err(|error| EditBatchError {
        code: "VALIDATION_FAILED",
        message: error.to_string(),
    })?;
    if args.actions.is_empty() || args.actions.len() > MAX_EDIT_ACTIONS {
        return Err(EditBatchError {
            code: "INVALID_ARGUMENTS",
            message: format!("A batch requires 1..{} edit actions", MAX_EDIT_ACTIONS),
        });
    }

    let mut report = BatchReport::default();
    let existing_instances: std::collections::HashSet<_> = project
        .component_source()
        .instances
        .iter()
        .map(|instance| instance.id)
        .collect();
    let outcome = project
        .edit_batch(
            "CLI edit",
            |scratch| {
                for action in args.actions {
                    apply(scratch, action, &mut report)?;
                }
                // Capture, instantiate and duplicate generate instance names;
                // report them so the next command can address the instance.
                report.created_instances = scratch
                    .component_source()
                    .instances
                    .iter()
                    .filter(|instance| !existing_instances.contains(&instance.id))
                    .map(|instance| instance.name.clone())
                    .collect();
                Ok(())
            },
            args.check,
        )
        .map_err(|message| EditBatchError {
            code: "VALIDATION_FAILED",
            message,
        })?;

    let mut result = json!({
        "transaction_id": outcome.applied.as_ref().map(|transaction| &transaction.transaction_id),
        "changed_ids": outcome.changed_objects,
        "allocated_ids": outcome.allocated_objects,
        "check": args.check,
    });
    if args.check {
        result["names"] = json!(outcome.names);
    }
    if !report.created_instances.is_empty() {
        result["created_instances"] = json!(report.created_instances);
    }
    if !report.removed_assets.is_empty() {
        result["removed_assets"] = json!(report.removed_assets);
    }
    if !report.recovered_assets.is_empty() {
        result["recovered_assets"] = json!(report.recovered_assets);
    }
    Ok(result)
}

/// Side effects of a batch that are not object changes.
#[derive(Default)]
pub(crate) struct BatchReport {
    /// Images of deleted PictureGraphics that were discarded with them.
    removed_assets: Vec<String>,
    /// Images of deleted PictureGraphics kept as available graphics.
    recovered_assets: Vec<String>,
    /// Names of component instances the batch created, in creation order.
    created_instances: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditAction {
    #[serde(flatten)]
    pub kind: EditActionKind,
    #[serde(default, rename = "_line")]
    pub line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EditActionKind {
    DeferredCommand {
        command: serde_json::Value,
        base: std::path::PathBuf,
        assets: BTreeMap<String, Vec<u8>>,
    },
    Operation {
        operation: Operation,
    },
    Component {
        action: ComponentIntent,
    },
    AuthorComponent {
        action: crate::cli::component_authoring::ComponentAuthoringAction,
    },
    Settings {
        values: BTreeMap<String, String>,
    },
    SetProperties {
        object: ObjectTarget,
        values: BTreeMap<PropertyKey, String>,
        /// Pad the string `value` (the new one, or the current one when none
        /// is assigned) with trailing spaces to this many characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<usize>,
    },
    Relationship {
        #[serde(default)]
        object: Option<ObjectTarget>,
        operation: Operation,
        /// Keep a deleted PictureGraphic's image as an available graphic.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_image: bool,
        /// Remove the deleted object's placements in its parents first.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unplace: bool,
    },
    RelationshipEdit {
        edit: RelationshipEdit,
    },
    ObjectDuplicate {
        object: ObjectTarget,
        name: Option<String>,
    },
    ObjectCreate {
        object_type: ObjectType,
        name: String,
        override_id: Option<u16>,
    },
    ObjectRename {
        object: ObjectTarget,
        name: String,
    },
    ObjectIdOverride {
        object: ObjectTarget,
        id_overridden: bool,
        new_id: Option<u16>,
    },
    ObjectOrder {
        names: Vec<String>,
    },
    ObjectIdAuto {
        object_id: u16,
    },
    ObjectIdReassign {
        #[serde(default)]
        include_overrides: bool,
        #[serde(default)]
        mappings: Option<Vec<(u16, u16)>>,
    },
    ObjectFieldSet {
        object: ObjectTarget,
        property: PropertyKey,
        field: String,
        values: Vec<String>,
    },
    ObjectArraySet {
        object: ObjectTarget,
        property: PropertyKey,
        field: String,
        index: usize,
        values: Vec<String>,
    },
    ObjectArrayAppend {
        object: ObjectTarget,
        property: PropertyKey,
        field: String,
        values: Vec<String>,
    },
    ObjectArrayRemove {
        object: ObjectTarget,
        property: PropertyKey,
        field: String,
        index: usize,
    },
    ObjectArrayClear {
        object: ObjectTarget,
        property: PropertyKey,
        field: String,
    },
    ObjectBytesSet {
        object: ObjectTarget,
        property: PropertyKey,
        #[serde(with = "base64_bytes")]
        bytes: Vec<u8>,
    },
    IdRangeSet {
        object_type: ObjectType,
        start: u16,
        end: u16,
    },
    IdRangeReset,
    Terminal {
        edit: crate::cli::terminals::TerminalEdit,
    },
    ComponentCapture {
        root: u16,
        name: String,
        #[serde(default)]
        keep_external_references: bool,
    },
    ComponentMove {
        instance_id: ComponentInstanceId,
        x: i32,
        y: i32,
    },
    ComponentDelete {
        instance_id: ComponentInstanceId,
    },
    ComponentDuplicate {
        instance_id: ComponentInstanceId,
        x: i32,
        y: i32,
    },
    ComponentDetach {
        instance_id: ComponentInstanceId,
    },
    ComponentDefinitionRename {
        component_id: ComponentId,
        name: String,
    },
    ComponentDefinitionDuplicate {
        component_id: ComponentId,
    },
    ComponentDefinitionDelete {
        component_id: ComponentId,
    },
    ComponentNodeSet {
        component_id: ComponentId,
        node_id: ComponentNodeId,
        property: PropertyKey,
        value: String,
    },
    ComponentNodeReference {
        component_id: ComponentId,
        node_id: ComponentNodeId,
        property: PropertyKey,
        target: String,
    },
    ComponentParameterAdd {
        component_id: ComponentId,
        parameter: ParameterInput,
    },
    ComponentParameterSet {
        component_id: ComponentId,
        parameter: ParameterInput,
    },
    ComponentParameterRemove {
        component_id: ComponentId,
        parameter_id: ComponentParameterId,
    },
    ComponentOverride {
        instance_id: ComponentInstanceId,
        parameter: String,
        value: String,
    },
    ComponentReset {
        instance_id: ComponentInstanceId,
        parameter: String,
    },
    GraphicImport {
        filename: String,
        #[serde(rename = "bytes_base64", with = "base64_bytes")]
        bytes: Vec<u8>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        asset_id: Option<crate::graphics::GraphicAssetId>,
        #[serde(default)]
        original_file_name: Option<String>,
        #[serde(default)]
        clear_original_name: bool,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        tags: Vec<String>,
    },
    GraphicAssignFile {
        object: u16,
        #[serde(with = "base64_bytes")]
        bytes: Vec<u8>,
        format: crate::graphics::PictureGraphicFormat,
        encoding: crate::graphics::DataCodeType,
    },
    MacroAppend {
        object: ObjectTarget,
        instruction: String,
        #[serde(default)]
        arguments: Vec<String>,
    },
    ObjectMetadataSet {
        object: ObjectTarget,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "nullable_update"
        )]
        name: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "nullable_update"
        )]
        description: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "nullable_update"
        )]
        notes: Option<Option<String>>,
        #[serde(default)]
        tags: Option<Vec<String>>,
        #[serde(default)]
        id_overridden: Option<bool>,
    },
    GraphicAssign {
        asset_id: crate::graphics::GraphicAssetId,
        object: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        options: Option<crate::graphics::conversion::ConversionOptions>,
    },
    GraphicConvert {
        object: u16,
        options: crate::graphics::conversion::ConversionOptions,
    },
    GraphicCreatePicture {
        asset_id: crate::graphics::GraphicAssetId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        options: Option<crate::graphics::conversion::ConversionOptions>,
    },
    GraphicRename {
        asset_id: crate::graphics::GraphicAssetId,
        name: String,
    },
    GraphicDelete {
        asset_id: crate::graphics::GraphicAssetId,
    },
}

// Missing means leave unchanged; an explicit null means clear the field.
fn nullable_update<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Relationship edits whose values depend on the current project content.
/// Targets remain symbolic until the atomic batch is applied, allowing earlier
/// actions in that batch to create or rename the referenced objects.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelationshipEdit {
    ListSet {
        object: ObjectTarget,
        required: Option<bool>,
        objects: Vec<Option<ObjectTarget>>,
    },
    ListInsert {
        object: ObjectTarget,
        index: usize,
        target: Option<ObjectTarget>,
    },
    ListRemove {
        object: ObjectTarget,
        index: usize,
    },
    MacroBindings {
        object: ObjectTarget,
        replace: bool,
        bindings: Vec<MacroReferenceTarget>,
    },
    MacroUnbind {
        object: ObjectTarget,
        event: Event,
    },
    MacroOrder {
        object: ObjectTarget,
        events: Vec<Event>,
    },
    LabelSet {
        object: ObjectTarget,
        replace: bool,
        id: ObjectTarget,
        string: Option<ObjectTarget>,
        graphic: Option<ObjectTarget>,
        font: u8,
    },
    LabelRemove {
        object: ObjectTarget,
        id: ObjectTarget,
    },
    LabelClear {
        object: ObjectTarget,
    },
    PlacementMove {
        parent: ObjectTarget,
        child: ObjectTarget,
        x: i16,
        y: i16,
        occurrence: Option<usize>,
    },
    PlacementRemove {
        parent: ObjectTarget,
        child: ObjectTarget,
        occurrence: Option<usize>,
    },
    /// Move named children (objects or component instances) of `parent`, or
    /// all of them, by a relative offset.
    PlacementShift {
        parent: ObjectTarget,
        dx: i32,
        dy: i32,
        #[serde(default)]
        children: Vec<String>,
        #[serde(default)]
        all: bool,
    },
    PlacementOrder {
        parent: ObjectTarget,
        children: Vec<ObjectTarget>,
    },
}

impl EditAction {
    pub fn new(kind: EditActionKind) -> Self {
        Self { kind, line: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParameterInput {
    #[serde(default)]
    pub id: Option<ComponentParameterId>,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub target_node: ComponentNodeId,
    pub property: ComponentParameterTarget,
    pub kind: ComponentParameterKind,
    #[serde(default)]
    pub default_value: Option<String>,
}

pub(crate) mod base64_bytes {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        STANDARD.decode(encoded).map_err(serde::de::Error::custom)
    }
}

use crate::graphics::integration::GraphicService;
use crate::{
    components::{
        plan_component_capture_with, ComponentDefinition, ComponentId, ComponentInstanceId,
        ComponentIntent, ComponentNodeId, ComponentParameter, ComponentParameterId,
        ComponentParameterKind, ComponentParameterTarget, ComponentService,
    },
    object_info::ObjectInfo,
    object_properties::{
        get_object_property, get_property_descriptors, PropertyKey, PropertySemantic,
    },
    operations::{
        object_list, object_refs, ChildPlacement, MacroReferenceTarget, ObjectReferenceList,
        ObjectTarget, ObjectTargetList, Operation,
    },
    EditorProject,
};
use ag_iso_stack::object_pool::{
    object::Object, object_attributes::ObjectLabel, NullableObjectId, ObjectId,
};
// Dispatch commands through the same services used by the editor.
fn apply_kind(
    project: &mut EditorProject,
    action: EditActionKind,
    report: &mut BatchReport,
) -> Result<(), String> {
    use EditActionKind as A;
    match action {
        A::DeferredCommand {
            command,
            base,
            assets,
        } => {
            let actions =
                crate::cli::commands::apply_deferred_command(project, command, base, assets)
                    .map_err(|error| error.to_string())?;
            for action in actions {
                apply_kind(project, action.kind, report)?;
            }
            Ok(())
        }
        A::ComponentCapture {
            root,
            name,
            keep_external_references,
        } => component_capture(project, root, &name, keep_external_references),
        A::AuthorComponent { action } => crate::cli::component_authoring::apply(project, action),
        A::ComponentMove { instance_id, x, y } => {
            ComponentService::move_instance(project, instance_id, x, y).map_err(|e| e.to_string())
        }
        A::ComponentDelete { instance_id } => {
            ComponentService::delete_component_instance(project, instance_id)
                .map_err(|e| e.to_string())
        }
        A::ComponentDuplicate { instance_id, x, y } => {
            ComponentService::duplicate_component_instance(project, instance_id, x, y)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        A::ComponentDetach { instance_id } => {
            ComponentService::detach_component_instance(project, instance_id)
                .map_err(|e| e.to_string())
        }
        A::ComponentDefinitionRename { component_id, name } => {
            let mut definition = definition(project, component_id)?;
            definition.name = name;
            ComponentService::edit_component_definition(project, definition)
                .map_err(|e| e.to_string())
        }
        A::ComponentDefinitionDuplicate { component_id } => {
            ComponentService::duplicate_definition(project, component_id)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        A::ComponentDefinitionDelete { component_id } => {
            ComponentService::delete_definition(project, component_id).map_err(|e| e.to_string())
        }
        A::ComponentNodeSet {
            component_id,
            node_id,
            property,
            value,
        } => component_node_set(project, component_id, node_id, property, &value),
        A::ComponentNodeReference {
            component_id,
            node_id,
            property,
            target,
        } => component_node_reference(project, component_id, node_id, property, &target),
        A::ComponentParameterAdd {
            component_id,
            parameter,
        } => component_parameter(project, component_id, parameter, false),
        A::ComponentParameterSet {
            component_id,
            parameter,
        } => component_parameter(project, component_id, parameter, true),
        A::ComponentParameterRemove {
            component_id,
            parameter_id,
        } => ComponentService::remove_component_parameter(project, component_id, parameter_id)
            .map_err(|e| e.to_string()),
        A::ComponentOverride {
            instance_id,
            parameter,
            value,
        } => component_override(project, instance_id, &parameter, &value),
        A::ComponentReset {
            instance_id,
            parameter,
        } => component_reset(project, instance_id, &parameter),
        A::ObjectDuplicate { object, name } => object_duplicate(project, &object, name.as_deref()),
        A::ObjectCreate {
            object_type,
            name,
            override_id,
        } => {
            validate_object_name(project, &name, None)?;
            operation(
                project,
                &Operation::CreateObject {
                    object_id: override_id,
                    object_type,
                    name,
                },
            )
        }
        A::ObjectRename { object, name } => {
            let object_id = resolve_object(project, &object)?;
            validate_object_name(project, &name, Some(object_id))?;
            operation(project, &Operation::RenameObject { object, name })
        }
        A::ObjectIdOverride {
            object,
            id_overridden,
            new_id,
        } => {
            let object_id = resolve_object(project, &object)?;
            if let Some(new_id) = new_id {
                operation(
                    project,
                    &Operation::SetObjectIdAssignment {
                        object_id,
                        new_id,
                        overridden: id_overridden,
                    },
                )
            } else {
                object_id_auto(project, object_id)
            }
        }
        A::ObjectOrder { names } => {
            let object_ids = names
                .iter()
                .map(|name| resolve_object(project, &ObjectTarget::Name { name: name.clone() }))
                .collect::<Result<Vec<_>, _>>()?;
            operation(project, &Operation::ReorderObjects { object_ids })
        }
        A::ObjectIdAuto { object_id } => object_id_auto(project, object_id),
        A::ObjectIdReassign {
            include_overrides,
            mappings,
        } => object_id_reassign(project, include_overrides, mappings),
        A::ObjectFieldSet {
            object,
            property,
            field,
            values,
        } => structured_property(
            project,
            object,
            property,
            StructuredEdit::Field(field, values),
        ),
        A::ObjectArraySet {
            object,
            property,
            field,
            index,
            values,
        } => structured_property(
            project,
            object,
            property,
            StructuredEdit::Array(field, ArrayEdit::Set(index, values)),
        ),
        A::ObjectArrayAppend {
            object,
            property,
            field,
            values,
        } => structured_property(
            project,
            object,
            property,
            StructuredEdit::Array(field, ArrayEdit::Append(values)),
        ),
        A::ObjectArrayRemove {
            object,
            property,
            field,
            index,
        } => structured_property(
            project,
            object,
            property,
            StructuredEdit::Array(field, ArrayEdit::Remove(index)),
        ),
        A::ObjectArrayClear {
            object,
            property,
            field,
        } => structured_property(
            project,
            object,
            property,
            StructuredEdit::Array(field, ArrayEdit::Clear),
        ),
        A::ObjectBytesSet {
            object,
            property,
            bytes,
        } => object_bytes_set(project, object, property, bytes),
        A::RelationshipEdit { edit } => relationship_edit(project, edit),
        A::Relationship {
            object,
            operation,
            keep_image,
            unplace,
        } => apply_relationship(project, object, operation, keep_image, unplace, report),
        A::IdRangeSet {
            object_type,
            start,
            end,
        } => {
            let mut ranges = project.object_id_ranges().clone();
            ranges.set_range(object_type, crate::ObjectIdRange { start, end });
            project.set_object_id_ranges(ranges)
        }
        A::IdRangeReset => project.reset_object_id_ranges(),
        A::Terminal { edit } => crate::cli::terminals::apply(project, edit),
        A::Operation { operation: op } => operation(project, &op),
        A::Component { action } => {
            ComponentService::apply_intents(project, &[action]).map_err(|e| e.to_string())
        }
        A::Settings { values } => settings(project, values),
        A::SetProperties {
            object,
            values,
            length,
        } => set_properties(project, object, values, length),
        A::GraphicImport {
            filename,
            bytes,
            name,
            asset_id,
            original_file_name,
            clear_original_name,
            description,
            tags,
        } => GraphicService::upload_with_metadata(
            project,
            &filename,
            bytes,
            asset_id.unwrap_or_default(),
            name,
            original_file_name,
            clear_original_name,
            description,
            Some(tags),
        )
        .map(|_| ())
        .map_err(|e| e.to_string()),
        A::GraphicAssignFile {
            object,
            bytes,
            format,
            encoding,
        } => GraphicService::assign_indexed_png(project, object, &bytes, format, encoding)
            .map_err(|e| e.to_string()),
        A::MacroAppend {
            object,
            instruction,
            arguments,
        } => macro_append(project, &object, &instruction, &arguments),
        A::ObjectMetadataSet {
            object,
            name,
            description,
            notes,
            tags,
            id_overridden,
        } => object_metadata_set(
            project,
            &object,
            name,
            description,
            notes,
            tags,
            id_overridden,
        ),
        A::GraphicAssign {
            asset_id,
            object,
            options,
        } => match options {
            Some(options) => GraphicService::convert_asset_into_picture_graphic_with_options(
                project, asset_id, object, &options,
            ),
            None => GraphicService::convert_asset_into_picture_graphic(project, asset_id, object),
        }
        .map_err(|e| e.to_string()),
        A::GraphicConvert { object, options } => {
            GraphicService::convert_picture(project, object, &options).map_err(|e| e.to_string())
        }
        A::GraphicCreatePicture { asset_id, options } => match options {
            Some(options) => GraphicService::create_picture_graphic_from_asset_with_options(
                project, asset_id, &options,
            ),
            None => GraphicService::create_picture_graphic_from_asset(project, asset_id),
        }
        .map(|_| ())
        .map_err(|e| e.to_string()),
        A::GraphicRename { asset_id, name } => {
            GraphicService::rename_available_asset(project, asset_id, name)
                .map_err(|e| e.to_string())
        }
        A::GraphicDelete { asset_id } => {
            GraphicService::delete_available_asset(project, asset_id).map_err(|e| e.to_string())
        }
    }
}

fn component_node_set(
    project: &mut EditorProject,
    component_id: ComponentId,
    node_id: ComponentNodeId,
    property: PropertyKey,
    lexical: &str,
) -> Result<(), String> {
    let definition = definition(project, component_id)?;
    let node = definition
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .ok_or_else(|| format!("Component node {node_id} not found"))?;
    let value = parse_node_property_value(project, node, property, lexical)?;
    ComponentService::apply_intents(
        project,
        &[
            crate::components::ComponentIntent::SetComponentMasterProperty {
                component_id,
                node_id,
                property,
                value,
                scope: crate::components::ComponentMasterScope::AllInstances,
            },
        ],
    )
    .map_err(|e| e.to_string())
}

fn component_node_reference(
    project: &mut EditorProject,
    component_id: ComponentId,
    node_id: ComponentNodeId,
    property: PropertyKey,
    target: &str,
) -> Result<(), String> {
    use crate::components::ComponentReference;
    let mut definition = definition(project, component_id)?;
    let node = definition
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .ok_or("Unknown component node")?;
    let descriptor = get_property_descriptors(node.object_type)
        .into_iter()
        .find(|descriptor| descriptor.name == property)
        .ok_or("Unknown node property")?;
    if !descriptor.writable
        || !matches!(
            descriptor.semantic,
            PropertySemantic::ObjectReference { .. }
        )
    {
        return Err(format!("'{property}' is not a writable reference"));
    }
    // `node:NAME` and `object:NAME` select one namespace; a bare name prefers
    // a node of this component and falls back to a pool object.
    let reference = if target == "null" {
        ComponentReference::Null
    } else if let Some(object_name) = target.strip_prefix("object:") {
        ComponentReference::ExternalObject(object_target(project, object_name)?)
    } else {
        let explicit_node = target.strip_prefix("node:");
        let node_name = explicit_node.unwrap_or(target);
        let matches: Vec<_> = definition
            .nodes
            .iter()
            .filter(|candidate| crate::smart_naming::names_equal(&candidate.name, node_name))
            .map(|candidate| candidate.id)
            .collect();
        match matches.as_slice() {
            [id] => ComponentReference::Internal(*id),
            [] if explicit_node.is_some() => {
                return Err(format!("No component node named '{node_name}'"))
            }
            [] => ComponentReference::ExternalObject(object_target(project, target)?),
            _ => return Err(format!("Ambiguous component node name '{node_name}'")),
        }
    };
    let bound = definition.parameters.iter_mut().find(|parameter| {
        parameter.target_node == node_id
            && parameter.property == ComponentParameterTarget::Property(property)
    });
    let authored = if let Some(parameter) = bound {
        parameter.default_value = match &reference {
            ComponentReference::Null => Value::Null,
            ComponentReference::ExternalObject(target) => {
                serde_json::to_value(target).map_err(|e| e.to_string())?
            }
            _ => {
                return Err(
                    "Remove the reference parameter before binding an internal node".into(),
                );
            }
        };
        ComponentReference::Parameter(parameter.id)
    } else {
        reference
    };
    let node = definition
        .nodes
        .iter_mut()
        .find(|node| node.id == node_id)
        .unwrap();
    node.properties.remove(&property);
    node.references.insert(property, authored);
    ComponentService::edit_component_definition(project, definition).map_err(|e| e.to_string())
}

fn component_capture(
    project: &mut EditorProject,
    root: u16,
    name: &str,
    keep_external_references: bool,
) -> Result<(), String> {
    // Keeping references means the planner leaves shared dependencies in the
    // pool, and the resulting external references are accepted.
    let plan =
        plan_component_capture_with(project, root, name.to_owned(), keep_external_references)
            .map_err(|e| e.to_string())?;
    if !keep_external_references && !plan.external_references.is_empty() {
        let pool = project.get_pool();
        let listed: Vec<_> = plan
            .external_references
            .iter()
            .map(|(node, property, target)| {
                let node = plan
                    .definition
                    .nodes
                    .iter()
                    .find(|candidate| candidate.id == *node)
                    .map_or("?", |candidate| candidate.name.as_str());
                let target = ag_iso_stack::object_pool::ObjectId::new(*target)
                    .ok()
                    .and_then(|id| pool.object_by_id(id))
                    .map_or_else(
                        || target.to_string(),
                        |object| project.get_object_info(object).get_name(object),
                    );
                format!("{node} {property} -> {target}")
            })
            .collect();
        return Err(format!(
            "The captured objects use objects outside the subtree ({}). Add --keep-shared-references to keep them as references to the existing objects",
            listed.join("; ")
        ));
    }
    ComponentService::create_component_from_selection(project, plan, keep_external_references)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn component_override(
    project: &mut EditorProject,
    instance_id: ComponentInstanceId,
    parameter_key: &str,
    lexical: &str,
) -> Result<(), String> {
    let source = project.component_source();
    let instance = source
        .instances
        .iter()
        .find(|instance| instance.id == instance_id)
        .ok_or_else(|| format!("Component instance {instance_id} not found"))?;
    let definition = source
        .definitions
        .get(&instance.component_id)
        .ok_or_else(|| format!("Component {} not found", instance.component_id))?;
    let parameter = find_parameter(definition, parameter_key)?;
    let value = {
        let node = definition
            .nodes
            .iter()
            .find(|node| node.id == parameter.target_node)
            .ok_or_else(|| format!("Component node {} not found", parameter.target_node))?;
        coerce_parameter_value(project, node, parameter.property, parameter.kind, lexical)?
    };
    ComponentService::set_component_override(project, instance_id, parameter.id, value)
        .map_err(|e| e.to_string())
}

fn component_reset(
    project: &mut EditorProject,
    instance_id: ComponentInstanceId,
    parameter_key: &str,
) -> Result<(), String> {
    let source = project.component_source();
    let instance = source
        .instances
        .iter()
        .find(|instance| instance.id == instance_id)
        .ok_or_else(|| format!("Component instance {instance_id} not found"))?;
    let definition = source
        .definitions
        .get(&instance.component_id)
        .ok_or_else(|| format!("Component {} not found", instance.component_id))?;
    let parameter = find_parameter(definition, parameter_key)?;
    ComponentService::reset_component_override(project, instance_id, parameter.id)
        .map_err(|e| e.to_string())
}

fn macro_append(
    project: &mut EditorProject,
    target: &ObjectTarget,
    instruction: &str,
    arguments: &[String],
) -> Result<(), String> {
    let object_id = resolve_object(project, target)?;
    let arguments = resolve_macro_object_arguments(project, instruction, arguments)?;
    let encoded = crate::macro_authoring::encode_macro_instruction(
        instruction,
        &arguments,
        project.vt_version,
    )?;
    let version = project.vt_version;
    project
        .edit_source("Append Macro instruction", |pool, _, _, _| {
            let id = ObjectId::new(object_id).map_err(|_| {
                crate::components::ComponentError::new("OBJECT_NOT_FOUND", "Invalid object ID")
            })?;
            let Some(Object::Macro(macro_object)) = pool.object_mut_by_id(id) else {
                return Err(crate::components::ComponentError::new(
                    "INVALID_OBJECT_TYPE",
                    format!("Object {object_id} is not a Macro"),
                ));
            };
            let mut commands = macro_object.commands.clone();
            commands.extend_from_slice(&encoded);
            crate::vt_macro_commands::validate_macro_commands(&commands, version).map_err(
                |error| crate::components::ComponentError::new("INVALID_MACRO_COMMANDS", error),
            )?;
            macro_object.commands = commands;
            Ok(())
        })
        .map_err(|error| error.to_string())
}

pub(crate) fn resolve_macro_object_arguments(
    project: &EditorProject,
    instruction: &str,
    arguments: &[String],
) -> Result<Vec<String>, String> {
    let mut indexes: Vec<(usize, bool)> = match instruction {
        "hide-show-object"
        | "enable-disable-object"
        | "select-input-object"
        | "change-size"
        | "change-background-colour"
        | "change-numeric-value"
        | "change-end-point"
        | "change-font-attributes"
        | "change-attribute"
        | "change-priority"
        | "change-string-value"
        | "change-string-value-wide"
        | "change-polygon-point"
        | "change-polygon-scale" => vec![(0, false)],
        "change-child-location" | "change-child-position" => vec![(0, false), (1, false)],
        "change-line-attributes" => vec![(0, false)],
        "change-fill-attributes" => vec![(0, false), (3, true)],
        "change-active-mask" => vec![(0, false), (1, true)],
        "change-soft-key-mask" => vec![(1, true), (2, true)],
        "change-list-item" => vec![(0, false), (2, true)],
        "change-object-label" => vec![(0, false), (1, true), (3, true)],
        "select-colour-map-or-palette" => vec![(0, true)],
        "execute-extended-macro" => vec![(0, false)],
        "execute-macro" => vec![(0, false)],
        "lock-unlock-mask" => vec![(1, false)],
        "graphics-context" => {
            let mut result = vec![(0, false)];
            if matches!(
                arguments.get(1).map(String::as_str),
                Some("set-line-attributes" | "set-fill-attributes" | "set-font-attributes")
            ) {
                result.push((2, true));
            } else if matches!(
                arguments.get(1).map(String::as_str),
                Some(
                    "draw-vt-object"
                        | "copy-canvas-to-picture-graphic"
                        | "copy-viewport-to-picture-graphic"
                )
            ) {
                result.push((2, false));
            }
            result
        }
        _ => Vec::new(),
    };
    indexes.sort_unstable();
    let mut resolved = arguments.to_vec();
    for (index, nullable) in indexes {
        let Some(value) = resolved.get_mut(index) else {
            continue;
        };
        if nullable && value == "null" {
            continue;
        }
        let literal_name = value.strip_prefix("name:").unwrap_or(value);
        *value = crate::cli::names::object_id(project, literal_name)?.to_string();
    }
    let value_index = match instruction {
        "change-attribute" => Some(2),
        "change-numeric-value" => Some(1),
        _ => None,
    };
    if let Some(value_index) = value_index {
        let target_id = resolved
            .first()
            .and_then(|value| value.parse::<u16>().ok())
            .ok_or_else(|| "Macro attribute target is missing or invalid".to_owned())?;
        let target = project
            .get_pool()
            .object_by_id(
                ObjectId::new(target_id).map_err(|e| format!("Invalid macro target ID: {e:?}"))?,
            )
            .ok_or_else(|| format!("Macro target object {target_id} not found"))?;
        let aid = if instruction == "change-attribute" {
            Some(
                arguments
                    .get(1)
                    .ok_or("Change Attribute requires an AID")?
                    .parse::<u8>()
                    .map_err(|_| "Change Attribute AID must be an integer")?,
            )
        } else {
            None
        };
        if let crate::macro_id_remap::MacroAttributeValueKind::LocalObjectId16 { value_offset } =
            crate::macro_id_remap::macro_attribute_value_kind(
                target.object_type(),
                aid,
                project.vt_version(),
            )
        {
            if let Some(value) = resolved.get_mut(value_index) {
                let id = if value == "null" {
                    u16::MAX
                } else {
                    crate::cli::names::object_id(
                        project,
                        value.strip_prefix("name:").unwrap_or(value),
                    )?
                };
                *value = (u32::from(id) << (value_offset * 8)).to_string();
            }
        }
    }
    Ok(resolved)
}

fn object_metadata_set(
    project: &mut EditorProject,
    target: &ObjectTarget,
    name: Option<Option<String>>,
    description: Option<Option<String>>,
    notes: Option<Option<String>>,
    tags: Option<Vec<String>>,
    id_overridden: Option<bool>,
) -> Result<(), String> {
    let object_id = resolve_object(project, target)?;
    if let Some(requested) = &name {
        let id =
            ObjectId::new(object_id).map_err(|error| format!("Invalid object ID: {error:?}"))?;
        let object = project
            .get_pool()
            .object_by_id(id)
            .ok_or_else(|| format!("Object {object_id} not found"))?;
        let effective = requested
            .clone()
            .unwrap_or_else(|| project.get_object_info(object).get_name(object));
        validate_object_name(project, &effective, Some(object_id))?;
    }
    project
        .edit_source("Edit object metadata", |pool, _, _, object_info| {
            let id = ObjectId::new(object_id).map_err(|_| {
                crate::components::ComponentError::new("OBJECT_NOT_FOUND", "Invalid object ID")
            })?;
            let object = pool.object_by_id(id).ok_or_else(|| {
                crate::components::ComponentError::new(
                    "OBJECT_NOT_FOUND",
                    format!("Object {object_id} not found"),
                )
            })?;
            let info = object_info
                .entry(id)
                .or_insert_with(|| ObjectInfo::new(object));
            if let Some(name) = name {
                info.name = name;
            }
            if let Some(description) = description {
                info.description = description;
            }
            if let Some(notes) = notes {
                info.notes = notes;
            }
            if let Some(tags) = tags {
                info.tags = tags;
            }
            if let Some(overridden) = id_overridden {
                info.id_overridden = overridden;
            }
            Ok(())
        })
        .map_err(|error| error.to_string())
}

fn component_parameter(
    project: &mut EditorProject,
    component_id: ComponentId,
    input: ParameterInput,
    edit: bool,
) -> Result<(), String> {
    let lexical = input.default_value.clone();
    let mut parameter = ComponentParameter {
        id: input.id.unwrap_or_default(),
        name: input.name,
        description: input.description,
        target_node: input.target_node,
        property: input.property,
        kind: input.kind,
        default_value: Value::Null,
    };
    if let Some(lexical) = lexical {
        let definition = definition(project, component_id)?;
        let node = definition
            .nodes
            .iter()
            .find(|node| node.id == parameter.target_node)
            .ok_or_else(|| format!("Component node {} not found", parameter.target_node))?;
        parameter.default_value =
            coerce_parameter_value(project, node, parameter.property, parameter.kind, &lexical)?;
    }
    if edit {
        ComponentService::edit_component_parameter(project, component_id, parameter)
    } else {
        ComponentService::add_component_parameter(project, component_id, parameter)
    }
    .map_err(|e| e.to_string())
}

fn find_parameter<'a>(
    definition: &'a ComponentDefinition,
    token: &str,
) -> Result<&'a ComponentParameter, String> {
    let matches: Vec<_> = definition
        .parameters
        .iter()
        .filter(|parameter| crate::smart_naming::names_equal(&parameter.name, token))
        .collect();
    match matches.as_slice() {
        [parameter] => Ok(parameter),
        [] => Err(format!("Unknown component parameter '{token}'")),
        _ => Err(format!("Ambiguous component parameter '{token}'")),
    }
}

fn coerce_parameter_value(
    project: &EditorProject,
    node: &crate::components::ComponentNode,
    target: ComponentParameterTarget,
    kind: ComponentParameterKind,
    lexical: &str,
) -> Result<Value, String> {
    match kind {
        ComponentParameterKind::Text => Ok(Value::String(lexical.to_owned())),
        ComponentParameterKind::Number => parse_number(lexical),
        ComponentParameterKind::Boolean => match lexical {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(format!("'{lexical}' must be true or false")),
        },
        ComponentParameterKind::Graphic => {
            let id = crate::cli::names::graphic_asset_id(project, lexical)?;
            serde_json::to_value(id).map_err(|error| error.to_string())
        }
        ComponentParameterKind::ObjectReference => {
            if lexical == "null" {
                Ok(Value::Null)
            } else {
                serde_json::to_value(object_target(project, lexical)?)
                    .map_err(|e| format!("Invalid object reference: {e}"))
            }
        }
        ComponentParameterKind::Colour => colour_value(project, lexical),
        ComponentParameterKind::Position => parse_position(lexical),
        ComponentParameterKind::Enum => match target {
            ComponentParameterTarget::Property(property) => {
                parse_node_property_value(project, node, property, lexical)
            }
            ComponentParameterTarget::Graphic | ComponentParameterTarget::Position => {
                Err("Graphic and position parameters do not accept enum values".into())
            }
        },
    }
}

/// Parse a position parameter value written as `X,Y` or `{"x":X,"y":Y}`.
pub(crate) fn parse_position(lexical: &str) -> Result<Value, String> {
    let position = if lexical.trim_start().starts_with('{') {
        serde_json::from_str::<crate::components::ComponentPosition>(lexical)
            .map_err(|e| format!("Invalid position '{lexical}': {e}"))?
    } else {
        let (x, y) = lexical
            .split_once(',')
            .ok_or_else(|| format!("Position '{lexical}' must be X,Y"))?;
        let coordinate = |raw: &str| {
            raw.trim()
                .parse::<i32>()
                .map_err(|_| format!("Position '{lexical}' must be X,Y with whole numbers"))
        };
        crate::components::ComponentPosition {
            x: coordinate(x)?,
            y: coordinate(y)?,
        }
    };
    serde_json::to_value(position).map_err(|e| e.to_string())
}

fn parse_node_property_value(
    project: &EditorProject,
    node: &crate::components::ComponentNode,
    property: PropertyKey,
    lexical: &str,
) -> Result<Value, String> {
    let prototype = node
        .properties
        .get(&property)
        .cloned()
        .or_else(|| get_object_property(&crate::default_object(node.object_type), property).ok())
        .ok_or_else(|| format!("No schema for '{property}'"))?;
    parse_property_value(project, node.object_type, property, &prototype, lexical)
}

fn object_duplicate(
    project: &mut EditorProject,
    source_target: &ObjectTarget,
    requested_name: Option<&str>,
) -> Result<(), String> {
    let source_id = resolve_object(project, source_target)?;
    let source = project
        .get_pool()
        .object_by_id(ObjectId::new(source_id).map_err(|e| format!("Invalid object ID: {e:?}"))?)
        .ok_or_else(|| format!("Object {source_id} not found"))?
        .clone();
    let object_type = source.object_type();
    let id = project
        .allocate_object_id(object_type)
        .map_err(|e| e.to_string())?
        .value();
    let source_info = project.get_object_info(&source);
    let base_name = requested_name
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Copy of {}", source_info.get_name(&source)));
    if base_name.trim().is_empty() {
        return Err("Duplicate object name cannot be empty".into());
    }
    let names: std::collections::HashSet<_> = project
        .get_pool()
        .objects()
        .iter()
        .map(|object| {
            crate::smart_naming::normalized_name(&project.get_object_info(object).get_name(object))
        })
        .collect();
    let mut name = base_name.clone();
    let mut suffix = 2_u32;
    while names.contains(&crate::smart_naming::normalized_name(&name)) {
        name = format!("{base_name}-{suffix}");
        suffix += 1;
    }
    let id = ObjectId::new(id).map_err(|e| format!("Invalid object ID: {e:?}"))?;
    let mut duplicate = source;
    duplicate
        .mut_id()
        .set_value(id.value())
        .map_err(|e| format!("Invalid duplicate object ID: {e:?}"))?;
    let mut info = ObjectInfo::new(&duplicate);
    info.name = Some(name);
    info.description = source_info.description;
    info.notes = source_info.notes;
    info.tags = source_info.tags;
    info.allowed_references = source_info.allowed_references;
    operation(
        project,
        &Operation::RestoreObject {
            object: duplicate,
            info: Some(info),
        },
    )?;
    Ok(())
}

fn validate_object_name(
    project: &EditorProject,
    candidate: &str,
    exclude_id: Option<u16>,
) -> Result<(), String> {
    let normalized = crate::smart_naming::normalized_name(candidate);
    if normalized.is_empty() {
        return Err("Object name cannot be empty".into());
    }
    if let Some(id) = exclude_id {
        if project
            .get_pool()
            .object_by_id(
                ObjectId::new(id).map_err(|error| format!("Invalid object ID: {error:?}"))?,
            )
            .is_some_and(|object| {
                crate::smart_naming::names_equal(
                    &project.get_object_info(object).get_name(object),
                    candidate,
                )
            })
        {
            return Ok(());
        }
    }
    if project.get_pool().objects().iter().any(|object| {
        Some(object.id().value()) != exclude_id
            && crate::smart_naming::names_equal(
                &project.get_object_info(object).get_name(object),
                candidate,
            )
    }) {
        return Err(format!("An object named '{candidate}' already exists"));
    }
    Ok(())
}

fn object_id_auto(project: &mut EditorProject, old_id: u16) -> Result<(), String> {
    let id = ObjectId::new(old_id).map_err(|e| format!("Invalid object ID: {e:?}"))?;
    let new_id = project.queue_use_automatic_object_id(id)?;
    // Drain the UI queue through its normal commit path.
    if !project.commit_queued("Use automatic object ID") && new_id != id {
        return Err("Could not assign automatic object ID".into());
    }
    Ok(())
}

fn object_id_reassign(
    project: &mut EditorProject,
    include_overrides: bool,
    mappings: Option<Vec<(u16, u16)>>,
) -> Result<(), String> {
    let plan = project.plan_id_reassignment(include_overrides)?;
    if let Some(supplied) = mappings {
        if supplied != plan.mappings {
            return Err("ID reassignment plan changed; inspect the current plan and retry".into());
        }
    }
    if plan.mappings.is_empty() {
        return Ok(());
    }
    operation(
        project,
        &Operation::RemapObjectIds {
            mappings: plan.mappings,
            target_types: plan.target_types,
        },
    )
}

enum StructuredEdit {
    Field(String, Vec<String>),
    Array(String, ArrayEdit),
}

enum ArrayEdit {
    Set(usize, Vec<String>),
    Append(Vec<String>),
    Remove(usize),
    Clear,
}

fn structured_property(
    project: &mut EditorProject,
    object_target: ObjectTarget,
    property: PropertyKey,
    edit: StructuredEdit,
) -> Result<(), String> {
    let object_id = resolve_object(project, &object_target)?;
    let object = project
        .get_pool()
        .object_by_id(ObjectId::new(object_id).map_err(|e| format!("Invalid object ID: {e:?}"))?)
        .ok_or_else(|| format!("Object {object_id} not found"))?;
    let descriptors = get_property_descriptors(object.object_type());
    let descriptor = descriptors
        .iter()
        .find(|descriptor| descriptor.name == property)
        .ok_or_else(|| format!("Unknown property '{property}'"))?;
    if !descriptor.writable {
        return Err(format!("Property '{property}' is read-only"));
    }
    let mut value = get_object_property(object, property).map_err(|e| e.to_string())?;
    match edit {
        StructuredEdit::Field(path, assignments) => {
            let slot = get_path(&value, &path)?;
            let replacement = edit_value(slot, &assignments, false)?;
            set_path(&mut value, &path, replacement)?;
        }
        StructuredEdit::Array(path, edit) => {
            let mut array_value = get_path(&value, &path)?.clone();
            edit_array(&mut array_value, property, &path, edit)?;
            set_path(&mut value, &path, array_value)?;
        }
    }

    operation(
        project,
        &Operation::SetProperty {
            object: ObjectTarget::id(object_id),
            property,
            value,
        },
    )
}

fn object_bytes_set(
    project: &mut EditorProject,
    object_target: ObjectTarget,
    property: PropertyKey,
    bytes: Vec<u8>,
) -> Result<(), String> {
    let object_id = resolve_object(project, &object_target)?;
    let value = Value::Array(bytes.into_iter().map(|byte| json!(byte)).collect());
    operation(
        project,
        &Operation::SetProperty {
            object: ObjectTarget::id(object_id),
            property,
            value,
        },
    )
}

fn apply_relationship(
    project: &mut EditorProject,
    target: Option<ObjectTarget>,
    mut op: Operation,
    keep_image: bool,
    unplace: bool,
    report: &mut BatchReport,
) -> Result<(), String> {
    let Operation::DeleteObject { object_id } = &mut op else {
        return operation(project, &op);
    };
    if let Some(target) = target {
        *object_id = resolve_object(project, &target)?;
    }
    let id = ag_iso_stack::object_pool::ObjectId::new(*object_id)
        .map_err(|_| format!("Invalid object ID {object_id}"))?;
    let blockers = project.delete_blockers(id, unplace);
    let object = project.get_pool().object_by_id(id);
    let name = object
        .map(|object| project.get_object_info(object).get_name(object))
        .unwrap_or_else(|| object_id.to_string());
    if !blockers.is_empty() {
        let hint = if !unplace && !project.placing_parents(id).is_empty() {
            " Add --unplace to remove its placements as part of the delete."
        } else {
            ""
        };
        return Err(format!(
            "Cannot delete {name}: it is {}.{hint}",
            blockers.join("; ")
        ));
    }
    // A PictureGraphic with an image; an empty one has nothing to keep.
    let has_image = matches!(
        object,
        Some(ag_iso_stack::object_pool::object::Object::PictureGraphic(picture))
            if picture.actual_width > 0 && picture.actual_height > 0
    );
    if unplace {
        for parent_id in project.placing_parents(id) {
            operation(
                project,
                &Operation::RemoveChild {
                    parent_id,
                    child_id: *object_id,
                },
            )?;
        }
    }
    if !keep_image {
        operation(project, &op)?;
        if has_image {
            report.removed_assets.push(name);
        }
        return Ok(());
    }
    let assets_before: std::collections::HashSet<_> =
        project.graphic_library().assets.keys().copied().collect();
    project.with_deleted_graphics_kept(|project| operation(project, &op))?;
    report.recovered_assets.extend(
        project
            .graphic_library()
            .assets
            .values()
            .filter(|asset| !assets_before.contains(&asset.id))
            .map(|asset| asset.name.clone()),
    );
    Ok(())
}

fn relationship_edit(project: &mut EditorProject, edit: RelationshipEdit) -> Result<(), String> {
    use RelationshipEdit as R;
    match edit {
        R::ListSet {
            object,
            required,
            objects,
        } => {
            let list = current_object_list(project, resolve_object(project, &object)?)?;
            if required.is_some_and(|required| {
                required != matches!(list, ObjectReferenceList::Required(_))
            }) {
                return Err("Requested list kind does not match this object's list type".into());
            }
            apply_object_list(project, object, list, objects)
        }
        R::ListInsert {
            object,
            index,
            target,
        } => {
            let list = current_object_list(project, resolve_object(project, &object)?)?;
            let mut targets = list_targets(&list);
            if index > targets.len() {
                return Err("List index is out of bounds".into());
            }
            targets.insert(index, target);
            apply_object_list(project, object, list, targets)
        }
        R::ListRemove { object, index } => {
            let list = current_object_list(project, resolve_object(project, &object)?)?;
            let mut targets = list_targets(&list);
            if index >= targets.len() {
                return Err("List index is out of bounds".into());
            }
            targets.remove(index);
            apply_object_list(project, object, list, targets)
        }
        R::MacroBindings {
            object,
            replace,
            bindings: replacements,
        } => {
            if replacements.iter().enumerate().any(|(i, binding)| {
                binding.event_id == Event::Reserved
                    || replacements[..i]
                        .iter()
                        .any(|previous| previous.event_id == binding.event_id)
            }) {
                return Err("Macro bindings require unique, non-reserved events".into());
            }
            let mut bindings = current_macro_refs(project, resolve_object(project, &object)?)?;
            if replace {
                bindings = replacements;
            } else {
                for replacement in replacements {
                    if let Some(current) = bindings
                        .iter_mut()
                        .find(|current| current.event_id == replacement.event_id)
                    {
                        current.macro_object = replacement.macro_object;
                    } else {
                        bindings.push(replacement);
                    }
                }
            }
            operation(
                project,
                &Operation::SetMacroReferences {
                    object,
                    macro_refs: bindings,
                },
            )
        }
        R::MacroUnbind { object, event } => {
            let mut bindings = current_macro_refs(project, resolve_object(project, &object)?)?;
            let len = bindings.len();
            bindings.retain(|binding| binding.event_id != event);
            if bindings.len() == len {
                return Err(format!("No macro is bound to event {event:?}"));
            }
            operation(
                project,
                &Operation::SetMacroReferences {
                    object,
                    macro_refs: bindings,
                },
            )
        }
        R::MacroOrder { object, events } => {
            let bindings = current_macro_refs(project, resolve_object(project, &object)?)?;
            if events.len() != bindings.len()
                || events
                    .iter()
                    .enumerate()
                    .any(|(i, event)| events[..i].contains(event))
            {
                return Err("Event order must list every bound event exactly once".into());
            }
            let ordered = events
                .into_iter()
                .map(|event| {
                    bindings
                        .iter()
                        .find(|binding| binding.event_id == event)
                        .cloned()
                        .ok_or_else(|| format!("Event {event:?} is not currently bound"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            operation(
                project,
                &Operation::SetMacroReferences {
                    object,
                    macro_refs: ordered,
                },
            )
        }
        R::LabelSet {
            object,
            replace,
            id,
            string,
            graphic,
            font,
        } => {
            let object_id = resolve_object(project, &object)?;
            let mut labels = current_labels(project, object_id)?;
            let label = ObjectLabel {
                id: ObjectId::new(resolve_object(project, &id)?)
                    .map_err(|e| format!("Invalid label ID: {e:?}"))?,
                string_variable_reference: NullableObjectId(
                    string
                        .map(|target| {
                            resolve_object(project, &target).and_then(|id| {
                                ObjectId::new(id).map_err(|e| format!("Invalid string ID: {e:?}"))
                            })
                        })
                        .transpose()?,
                ),
                graphic_representation: NullableObjectId(
                    graphic
                        .map(|target| {
                            resolve_object(project, &target).and_then(|id| {
                                ObjectId::new(id).map_err(|e| format!("Invalid graphic ID: {e:?}"))
                            })
                        })
                        .transpose()?,
                ),
                font_type: font,
            };
            if let Some(existing) = labels.iter_mut().find(|existing| existing.id == label.id) {
                if !replace {
                    return Err(format!("Label {} already exists", label.id.value()));
                }
                *existing = label;
            } else {
                labels.push(label);
            }
            operation(project, &Operation::SetObjectLabels { object_id, labels })
        }
        R::LabelRemove { object, id } => {
            let object_id = resolve_object(project, &object)?;
            let mut labels = current_labels(project, object_id)?;
            let id = resolve_object(project, &id)?;
            let len = labels.len();
            labels.retain(|label| label.id.value() != id);
            if labels.len() == len {
                return Err(format!("Label {id} not found"));
            }
            operation(project, &Operation::SetObjectLabels { object_id, labels })
        }
        R::LabelClear { object } => {
            let object_id = resolve_object(project, &object)?;
            current_labels(project, object_id)?;
            operation(
                project,
                &Operation::SetObjectLabels {
                    object_id,
                    labels: Vec::new(),
                },
            )
        }
        R::PlacementMove {
            parent,
            child,
            x,
            y,
            occurrence,
        } => update_placement(project, parent, child, occurrence, Some((x, y))),
        R::PlacementRemove {
            parent,
            child,
            occurrence,
        } => update_placement(project, parent, child, occurrence, None),
        R::PlacementShift {
            parent,
            dx,
            dy,
            children,
            all,
        } => shift_placements(project, parent, dx, dy, &children, all),
        R::PlacementOrder { parent, children } => {
            let parent_id = resolve_object(project, &parent)?;
            let mut remaining = current_placements(project, parent_id)?;
            if children.len() != remaining.len() {
                return Err("placement order must list every child occurrence exactly once".into());
            }
            let mut ordered = Vec::with_capacity(children.len());
            for child in children {
                let id = resolve_object(project, &child)?;
                let index = remaining
                    .iter()
                    .position(|placement| placement.child == ObjectTarget::id(id))
                    .ok_or_else(|| {
                        format!("Child {id} is missing or repeated in placement order")
                    })?;
                ordered.push(remaining.remove(index));
            }
            operation(
                project,
                &Operation::SetChildren {
                    parent,
                    children: ordered,
                },
            )
        }
    }
}

fn update_placement(
    project: &mut EditorProject,
    parent: ObjectTarget,
    child: ObjectTarget,
    occurrence: Option<usize>,
    position: Option<(i16, i16)>,
) -> Result<(), String> {
    let parent_id = resolve_object(project, &parent)?;
    let child_id = resolve_object(project, &child)?;
    let mut placements = current_placements(project, parent_id)?;
    let index = find_placement_index(&placements, child_id, occurrence)?;
    if let Some((x, y)) = position {
        placements[index].x = x;
        placements[index].y = y;
    } else {
        placements.remove(index);
    }
    operation(
        project,
        &Operation::SetChildren {
            parent,
            children: placements,
        },
    )
}

fn shift_placements(
    project: &mut EditorProject,
    parent: ObjectTarget,
    dx: i32,
    dy: i32,
    children: &[String],
    all: bool,
) -> Result<(), String> {
    let parent_id = resolve_object(project, &parent)?;
    let parent_name = project
        .get_pool()
        .object_by_id(ObjectId::new(parent_id).map_err(|e| format!("Invalid object ID: {e:?}"))?)
        .map(|object| project.get_object_info(object).get_name(object))
        .unwrap_or_else(|| parent_id.to_string());
    let mut placements = current_placements(project, parent_id)?;
    let instances: Vec<_> = project
        .component_source()
        .instances
        .iter()
        .filter(|instance| {
            instance.parent == crate::components::EditorParentRef::Primitive(parent_id)
        })
        .map(|instance| (instance.id, instance.name.clone(), instance.x, instance.y))
        .collect();
    // Which placements and instances move.
    let mut move_children: Vec<ObjectTarget> = Vec::new();
    let mut move_instances = Vec::new();
    if all {
        move_children.extend(placements.iter().map(|placement| placement.child.clone()));
        move_instances.extend(instances.iter().cloned());
    } else {
        for name in children {
            if let Some(instance) = instances
                .iter()
                .find(|instance| crate::smart_naming::names_equal(&instance.1, name))
            {
                move_instances.push(instance.clone());
                continue;
            }
            let child = ObjectTarget::id(resolve_object(
                project,
                &crate::cli::commands::typed_target(name),
            )?);
            if !placements.iter().any(|placement| placement.child == child) {
                return Err(format!(
                    "'{name}' is neither placed in {parent_name} nor a component instance there"
                ));
            }
            move_children.push(child);
        }
    }
    if move_children.is_empty() && move_instances.is_empty() {
        return Err(format!(
            "{parent_name} has no placements or component instances to shift"
        ));
    }
    let shifted = |value: i32, by: i32, what: &str| -> Result<i32, String> {
        value
            .checked_add(by)
            .filter(|value| i16::try_from(*value).is_ok())
            .ok_or_else(|| format!("Shifting {what} by {by} leaves the 16-bit coordinate range"))
    };
    for placement in placements
        .iter_mut()
        .filter(|placement| move_children.contains(&placement.child))
    {
        placement.x = shifted(placement.x.into(), dx, "x")? as i16;
        placement.y = shifted(placement.y.into(), dy, "y")? as i16;
    }
    let mut moved_instances = Vec::new();
    for (id, _, x, y) in move_instances {
        moved_instances.push((id, shifted(x, dx, "x")?, shifted(y, dy, "y")?));
    }
    // One source edit for placements and instances, validated once, so an
    // overflow error lists everything the shift would push out.
    let mut context = crate::operations::OperationContext {
        vt_version: project.vt_version(),
        ..Default::default()
    };
    project
        .edit_source("Shift placements", |pool, source, _, info| {
            if !move_children.is_empty() {
                Operation::SetChildren {
                    parent: ObjectTarget::id(parent_id),
                    children: placements,
                }
                .apply(pool, info, &mut context)
                .map_err(|e| {
                    crate::components::ComponentError::new("PLACEMENT_SHIFT_INVALID", e.to_string())
                })?;
            }
            for (id, x, y) in moved_instances {
                let instance = source
                    .instances
                    .iter_mut()
                    .find(|instance| instance.id == id)
                    .expect("instance listed above");
                instance.x = x;
                instance.y = y;
            }
            Ok(())
        })
        .map_err(|e| e.to_string())
}

fn current_object_list(
    project: &EditorProject,
    object_id: u16,
) -> Result<ObjectReferenceList, String> {
    let id = ObjectId::new(object_id).map_err(|e| format!("Invalid object ID: {e:?}"))?;
    let object = project
        .get_pool()
        .object_by_id(id)
        .ok_or_else(|| format!("Object {object_id} not found"))?;
    object_list(object)
        .ok_or_else(|| format!("Object {object_id} does not own an ordered object list"))
}

fn list_targets(list: &ObjectReferenceList) -> Vec<Option<ObjectTarget>> {
    match list {
        ObjectReferenceList::Required(ids) => ids
            .iter()
            .map(|id| Some(ObjectTarget::id(id.value())))
            .collect(),
        ObjectReferenceList::Nullable(ids) => ids
            .iter()
            .map(|id| id.0.map(|id| ObjectTarget::id(id.value())))
            .collect(),
    }
}

fn apply_object_list(
    project: &mut EditorProject,
    object: ObjectTarget,
    current: ObjectReferenceList,
    targets: Vec<Option<ObjectTarget>>,
) -> Result<(), String> {
    let objects = match current {
        ObjectReferenceList::Required(_) => {
            let ids = targets
                .into_iter()
                .map(|target| {
                    let target = target.ok_or("Required object lists cannot contain null")?;
                    resolve_object(project, &target).map(ObjectTarget::id)
                })
                .collect::<Result<Vec<_>, _>>()?;
            ObjectTargetList::Required(ids)
        }
        ObjectReferenceList::Nullable(_) => ObjectTargetList::Nullable(
            targets
                .into_iter()
                .map(|target| {
                    target
                        .map(|target| resolve_object(project, &target).map(ObjectTarget::id))
                        .transpose()
                })
                .collect::<Result<Vec<_>, _>>()?,
        ),
    };
    operation(project, &Operation::SetObjectList { object, objects })
}

fn current_macro_refs(
    project: &EditorProject,
    object_id: u16,
) -> Result<Vec<MacroReferenceTarget>, String> {
    let object = project
        .get_pool()
        .object_by_id(ObjectId::new(object_id).map_err(|e| format!("Invalid object ID: {e:?}"))?)
        .ok_or_else(|| format!("Object {object_id} not found"))?;
    crate::operations::macro_refs(object)
        .map(|references| {
            references
                .iter()
                .map(|reference| MacroReferenceTarget {
                    event_id: reference.event_id,
                    macro_object: ObjectTarget::id(reference.macro_id.into()),
                })
                .collect()
        })
        .ok_or_else(|| format!("Object {object_id} does not support macro bindings"))
}

fn current_labels(project: &EditorProject, object_id: u16) -> Result<Vec<ObjectLabel>, String> {
    let object = project
        .get_pool()
        .object_by_id(ObjectId::new(object_id).map_err(|e| format!("Invalid object ID: {e:?}"))?)
        .ok_or_else(|| format!("Object {object_id} not found"))?;
    match object {
        Object::ObjectLabelReferenceList(list) => Ok(list.object_labels.clone()),
        _ => Err(format!(
            "Object {object_id} is not an ObjectLabelReferenceList"
        )),
    }
}

fn current_placements(
    project: &EditorProject,
    parent_id: u16,
) -> Result<Vec<ChildPlacement>, String> {
    let parent = project
        .get_pool()
        .object_by_id(ObjectId::new(parent_id).map_err(|e| format!("Invalid object ID: {e:?}"))?)
        .ok_or_else(|| format!("Parent object {parent_id} not found"))?;
    object_refs(parent)
        .map(|references| {
            references
                .iter()
                .map(|reference| ChildPlacement {
                    child: ObjectTarget::id(reference.id.value()),
                    x: reference.offset.x,
                    y: reference.offset.y,
                })
                .collect()
        })
        .ok_or_else(|| format!("Object {parent_id} does not own positioned children"))
}

fn find_placement_index(
    placements: &[ChildPlacement],
    child_id: u16,
    occurrence: Option<usize>,
) -> Result<usize, String> {
    let matches: Vec<_> = placements
        .iter()
        .enumerate()
        .filter_map(|(index, placement)| {
            (placement.child == ObjectTarget::id(child_id)).then_some(index)
        })
        .collect();
    match occurrence {
        Some(occurrence) => matches.get(occurrence).copied().ok_or_else(|| {
            format!("Placement occurrence {occurrence} not found for child {child_id}")
        }),
        None if matches.len() == 1 => Ok(matches[0]),
        None if matches.is_empty() => {
            Err(format!("Child {child_id} is not placed under this parent"))
        }
        None => Err(format!(
            "Child {child_id} has {} placements; specify --occurrence",
            matches.len()
        )),
    }
}

fn object_target(project: &EditorProject, value: &str) -> Result<ObjectTarget, String> {
    let target = ObjectTarget::Name {
        name: value.strip_prefix("name:").unwrap_or(value).to_owned(),
    };
    // Resolve names now so callers get useful ambiguity and missing-name errors
    // before the lower-level operation validator reports a generic target error.
    resolve_object(project, &target)?;
    Ok(target)
}

fn set_path(value: &mut Value, path: &str, replacement: Value) -> Result<(), String> {
    if path.is_empty() {
        *value = replacement;
        return Ok(());
    }
    let mut parts = path.split('.').peekable();
    let mut current = value;
    while let Some(part) = parts.next() {
        let is_last = parts.peek().is_none();
        if let Ok(index) = part.parse::<usize>() {
            let array = current
                .as_array_mut()
                .ok_or("Field path expected an array")?;
            current = array.get_mut(index).ok_or("Field index is out of bounds")?;
        } else {
            let object = current
                .as_object_mut()
                .ok_or("Field path expected an object")?;
            if is_last {
                let slot = object
                    .get_mut(part)
                    .ok_or_else(|| format!("Unknown field '{part}'"))?;
                *slot = replacement;
                return Ok(());
            }
            current = object
                .get_mut(part)
                .ok_or_else(|| format!("Unknown field '{part}'"))?;
        }
        if is_last {
            *current = replacement;
            return Ok(());
        }
    }
    Err("Field path cannot be empty".into())
}

fn get_path<'a>(value: &'a Value, path: &str) -> Result<&'a Value, String> {
    if path.is_empty() {
        return Ok(value);
    }
    let mut current = value;
    for part in path.split('.') {
        if let Ok(index) = part.parse::<usize>() {
            current = current
                .as_array()
                .and_then(|array| array.get(index))
                .ok_or("Field index is out of bounds")?;
        } else {
            current = current
                .as_object()
                .and_then(|object| object.get(part))
                .ok_or_else(|| format!("Unknown field '{part}'"))?;
        }
    }
    Ok(current)
}

fn resolve_object(project: &EditorProject, target: &ObjectTarget) -> Result<u16, String> {
    match target {
        ObjectTarget::Id { id } => Ok(*id),
        ObjectTarget::Name { name } => crate::cli::names::object_id(project, name),
    }
}

fn definition(project: &EditorProject, id: ComponentId) -> Result<ComponentDefinition, String> {
    project
        .component_source()
        .definitions
        .get(&id)
        .cloned()
        .ok_or_else(|| format!("Component {id} not found"))
}

/// Apply one command through the normal editor services.
pub(crate) fn apply(
    project: &mut EditorProject,
    action: EditAction,
    report: &mut BatchReport,
) -> Result<(), String> {
    apply_kind(project, action.kind, report).map_err(|error| match action.line {
        Some(line) => format!("line {line}: {error}"),
        None => error,
    })
}

fn operation(project: &mut EditorProject, op: &Operation) -> Result<(), String> {
    let mut transaction = crate::operations::OperationTransaction::new(Some("CLI edit".into()));
    transaction.add_operation(op.clone());
    project
        .execute_transaction(transaction)
        .map(|_| ())
        .map_err(|error| match &error {
            // The reported name is not always the missing one (it can be the
            // parent): explain a component object name if the operation has
            // one, else report its first name target that does not resolve.
            crate::operations::OperationError::ObjectNameNotFound(_) => {
                fn name_targets<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
                    match value {
                        Value::Array(items) => {
                            items.iter().for_each(|item| name_targets(item, found))
                        }
                        Value::Object(fields) => match (fields.len(), fields.get("name")) {
                            // An untagged ObjectTarget::Name.
                            (1, Some(Value::String(name))) => found.push(name),
                            _ => fields.values().for_each(|item| name_targets(item, found)),
                        },
                        _ => {}
                    }
                }
                let value = serde_json::to_value(op).unwrap_or_default();
                let mut found = Vec::new();
                name_targets(&value, &mut found);
                let unresolved: Vec<_> = found
                    .into_iter()
                    .filter(|name| crate::cli::names::object_id(project, name).is_err())
                    .collect();
                unresolved
                    .iter()
                    .find_map(|name| crate::cli::names::component_object_guidance(project, name))
                    .or_else(|| {
                        unresolved
                            .first()
                            .and_then(|name| crate::cli::names::object_id(project, name).err())
                    })
                    .unwrap_or_else(|| error.to_string())
            }
            _ => error.to_string(),
        })
}

fn parse_number(raw: &str) -> Result<Value, String> {
    if let Ok(value) = raw.parse::<i64>() {
        return Ok(json!(value));
    }
    if let Ok(value) = raw.parse::<u64>() {
        return Ok(json!(value));
    }
    raw.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(|n| json!(n))
        .ok_or_else(|| format!("'{raw}' must be a finite number"))
}

fn parse_scalar(prototype: &Value, raw: &str) -> Result<Value, String> {
    match prototype {
        Value::String(_) => Ok(Value::String(raw.into())),
        Value::Bool(_) => raw
            .parse::<bool>()
            .map(Value::Bool)
            .map_err(|_| "Expected true or false".into()),
        Value::Number(n) if n.is_i64() => raw
            .parse::<i64>()
            .map(|n| json!(n))
            .map_err(|_| "Expected an integer".into()),
        Value::Number(n) if n.is_u64() => raw
            .parse::<u64>()
            .map(|n| json!(n))
            .map_err(|_| "Expected a nonnegative integer".into()),
        Value::Number(_) => parse_number(raw),
        _ => Err("Use field assignments or an array command for structured values".into()),
    }
}

fn colour_value(project: &EditorProject, raw: &str) -> Result<Value, String> {
    crate::effective_colour::resolve(project.get_pool(), raw).map(|resolved| json!(resolved.index))
}

fn parse_property_value(
    project: &EditorProject,
    ty: ObjectType,
    property: PropertyKey,
    prototype: &Value,
    raw: &str,
) -> Result<Value, String> {
    let descriptor = get_property_descriptors(ty)
        .into_iter()
        .find(|d| d.name == property)
        .ok_or_else(|| format!("Unknown property '{property}'"))?;
    if !descriptor.writable {
        return Err(format!("Property '{property}' is read-only"));
    }
    let choices: Vec<_> = descriptor
        .enum_choices
        .iter()
        .filter(|choice| {
            crate::vt_compatibility::supported_enum_value(
                ty,
                property,
                choice,
                project.vt_version(),
            )
        })
        .collect();
    match descriptor.semantic {
        PropertySemantic::Colour => colour_value(project, raw),
        PropertySemantic::ObjectReference { .. } => {
            Err("Use the reference command for object references".into())
        }
        PropertySemantic::Enum => choices
            .iter()
            .copied()
            .find(|choice| {
                choice.as_str() == Some(raw) || (!choice.is_string() && choice.to_string() == raw)
            })
            .cloned()
            .ok_or_else(|| {
                format!(
                    "Invalid '{property}' value '{raw}' for VT{}; choices: {}",
                    u8::from(project.vt_version()),
                    choices
                        .iter()
                        .map(|v| v
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| v.to_string()))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }),
        _ => parse_scalar(prototype, raw).map_err(|e| format!("{property}: {e}")),
    }
}

fn set_properties(
    project: &mut EditorProject,
    target: ObjectTarget,
    values: BTreeMap<PropertyKey, String>,
    length: Option<usize>,
) -> Result<(), String> {
    let id = resolve_object(project, &target)?;
    let object = project
        .get_pool()
        .object_by_id(ObjectId::new(id).map_err(|e| format!("Invalid ID: {e:?}"))?)
        .ok_or_else(|| format!("Object {id} not found"))?;
    let mut transaction =
        crate::operations::OperationTransaction::new(Some("Set object properties".into()));
    if let Some(length) = length {
        if !matches!(
            object,
            Object::OutputString(_) | Object::InputString(_) | Object::StringVariable(_)
        ) {
            return Err(format!(
                "length= applies to Output String, Input String and String Variable objects, not {:?}",
                object.object_type()
            ));
        }
        if !values.contains_key(&PropertyKey::Value) {
            let current =
                get_object_property(object, PropertyKey::Value).map_err(|e| e.to_string())?;
            transaction.add_operation(Operation::SetProperty {
                object: ObjectTarget::id(id),
                property: PropertyKey::Value,
                value: crate::cli::string_authoring::pad_value(&current, length)?,
            });
        }
    }
    for (property, raw) in values {
        let descriptor = get_property_descriptors(object.object_type())
            .into_iter()
            .find(|d| d.name == property)
            .ok_or_else(|| format!("Unknown property '{property}'"))?;
        if !descriptor.writable {
            return Err(format!("Property '{property}' is read-only"));
        }
        transaction.add_operation(
            if matches!(
                descriptor.semantic,
                PropertySemantic::ObjectReference { .. }
            ) {
                Operation::SetObjectReference {
                    object: ObjectTarget::id(id),
                    property,
                    reference: if raw == "null" {
                        None
                    } else {
                        Some(object_target(project, &raw)?)
                    },
                }
            } else {
                let prototype = get_object_property(object, property).map_err(|e| e.to_string())?;
                let mut value = parse_property_value(
                    project,
                    object.object_type(),
                    property,
                    &prototype,
                    &raw,
                )?;
                if let (Some(length), PropertyKey::Value) = (length, property) {
                    value = crate::cli::string_authoring::pad_value(&value, length)?;
                }
                Operation::SetProperty {
                    object: ObjectTarget::id(id),
                    property,
                    value,
                }
            },
        );
    }
    project
        .execute_transaction(transaction)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn edit_value(prototype: &Value, inputs: &[String], complete: bool) -> Result<Value, String> {
    if !prototype.is_object() && !prototype.is_array() {
        let [raw] = inputs else {
            return Err("Expected one scalar value".into());
        };
        return parse_scalar(prototype, raw);
    }
    let mut value = prototype.clone();
    let mut fields = std::collections::HashSet::new();
    for input in inputs {
        let (path, raw) = input
            .split_once('=')
            .ok_or_else(|| format!("Expected field=value, got '{input}'"))?;
        if !fields.insert(path) {
            return Err(format!("Field '{path}' was supplied more than once"));
        }
        let replacement = parse_scalar(get_path(&value, path)?, raw)?;
        set_path(&mut value, path, replacement)?;
    }
    if inputs.is_empty() {
        return Err("Supply at least one field=value assignment".into());
    }
    if complete {
        fn leaves(value: &Value, prefix: String, result: &mut Vec<String>) {
            match value {
                Value::Object(object) => {
                    for (key, value) in object {
                        leaves(
                            value,
                            if prefix.is_empty() {
                                key.clone()
                            } else {
                                format!("{prefix}.{key}")
                            },
                            result,
                        );
                    }
                }
                Value::Array(array) => {
                    for (index, value) in array.iter().enumerate() {
                        leaves(value, format!("{prefix}.{index}"), result);
                    }
                }
                _ => result.push(prefix),
            }
        }
        let mut required = Vec::new();
        leaves(prototype, String::new(), &mut required);
        if let Some(missing) = required.iter().find(|p| !fields.contains(p.as_str())) {
            return Err(format!("Missing required field '{missing}'"));
        }
    }
    Ok(value)
}

fn edit_array(
    value: &mut Value,
    property: PropertyKey,
    path: &str,
    edit: ArrayEdit,
) -> Result<(), String> {
    let array = value.as_array_mut().ok_or("Field is not an array")?;
    match edit {
        ArrayEdit::Set(index, assignments) => {
            let slot = array.get_mut(index).ok_or("Array index is out of bounds")?;
            *slot = edit_value(slot, &assignments, false)?;
        }
        ArrayEdit::Append(assignments) => {
            let prototype =
                crate::object_properties::property_array_element_schema_at(property, path)
                    .or_else(|| array.first().cloned())
                    .ok_or_else(|| format!("No element schema for '{property}.{path}'"))?;
            array.push(edit_value(&prototype, &assignments, true)?);
        }
        ArrayEdit::Remove(index) => {
            if index >= array.len() {
                return Err("Array index is out of bounds".into());
            }
            array.remove(index);
        }
        ArrayEdit::Clear => array.clear(),
    }
    Ok(())
}

fn settings(project: &mut EditorProject, values: BTreeMap<String, String>) -> Result<(), String> {
    let mut mask = project.mask_size;
    let mut size = project.soft_key_size();
    let mut version = project.vt_version();
    let mut layout = project.soft_key_layout();
    let mut id_ranges = project.object_id_ranges().clone();
    for (key, value) in values {
        if let Some(object_type) = key.strip_prefix("id_range.") {
            let object_type: ObjectType = serde_json::from_value(json!(object_type))
                .map_err(|_| format!("Unknown object type '{object_type}'"))?;
            let (start, end) = value
                .split_once(':')
                .ok_or_else(|| format!("{key} must be START:END"))?;
            let start: u16 = start
                .parse()
                .map_err(|_| format!("{key} start must be an integer from 0 to 65535"))?;
            let end: u16 = end
                .parse()
                .map_err(|_| format!("{key} end must be an integer from 0 to 65535"))?;
            id_ranges.set_range(object_type, crate::ObjectIdRange { start, end });
            continue;
        }
        match key.as_str() {
            "mask_size" => {
                mask = value
                    .parse()
                    .map_err(|_| "mask_size must be an integer from 1 to 65535")?
            }
            "soft_key_width" => {
                size.0 = value
                    .parse()
                    .map_err(|_| "soft_key_width must be an integer from 1 to 65535")?
            }
            "soft_key_height" => {
                size.1 = value
                    .parse()
                    .map_err(|_| "soft_key_height must be an integer from 1 to 65535")?
            }
            "vt_version" => {
                let raw: u8 = value
                    .parse()
                    .map_err(|_| "vt_version must be between 2 and 6")?;
                if !(2..=6).contains(&raw) {
                    return Err("vt_version must be between 2 and 6".into());
                }
                version = ag_iso_stack::object_pool::vt_version::VtVersion::try_from(raw)
                    .map_err(|_| "Unsupported VT version")?;
            }
            "arrangement" => {
                layout.arrangement = match value.as_str() {
                    "right" | "Right" => crate::soft_key_layout::SoftKeyArrangement::Right,
                    "bottom" | "Bottom" => crate::soft_key_layout::SoftKeyArrangement::Bottom,
                    _ => return Err("arrangement must be right or bottom".into()),
                }
            }
            "physical_key_count" => {
                layout.physical_key_count = value
                    .parse()
                    .map_err(|_| "physical_key_count must be an integer from 0 to 255")?
            }
            "keys_per_line" => {
                layout.keys_per_line = value
                    .parse()
                    .map_err(|_| "keys_per_line must be an integer from 0 to 255")?
            }
            "navigation_key_count" => {
                layout.navigation_key_count = value
                    .parse()
                    .map_err(|_| "navigation_key_count must be an integer from 0 to 255")?
            }
            _ => return Err(format!("Unknown project setting '{key}'")),
        }
    }
    project
        .set_project_configuration_with_id_ranges(mask, size, version, layout, id_ranges)
        .map_err(|e| e.to_string())
}
