use std::path::Path;

/// Return `None` only for a recognized upstream fix. Check every edit against
/// the original text so one edit cannot hide a missing or duplicate match.
pub fn patch_c_source(
    original: &Path,
    source: &str,
    already_patched: &[&str],
    replacements: &[(&str, &str)],
) -> Option<String> {
    let mut source = source.replace("\r\n", "\n");
    if !already_patched.is_empty() && already_patched.iter().all(|marker| source.contains(marker)) {
        return None;
    }

    let mut edits = Vec::new();
    for &(needle, replacement) in replacements {
        let matches: Vec<_> = source.match_indices(needle).collect();
        let count = matches.len();
        assert_eq!(
            count,
            1,
            "{}: expected exactly one occurrence of {needle:?}, found {count}",
            original.display()
        );
        let start = matches[0].0;
        edits.push((start, start + needle.len(), replacement));
    }
    edits.sort_unstable_by_key(|edit| edit.0);
    for (start, end, replacement) in edits.into_iter().rev() {
        source.replace_range(start..end, &replacement.replace("\r\n", "\n"));
    }
    Some(source)
}

pub fn prepare_height_field_c(original: &Path, source: &str) -> String {
    let patched = patch_c_source(original, source, &[], &[
        ("#include <stddef.h>", concat!("#include <stddef.h>\n", include_str!("height_field_range.inc"))),
        (r#"int columnStart = (int)floorf( clampedStart.x / scale.x );
	int columnEnd = (int)floorf( clampedEnd.x / scale.x );
	int rowStart = (int)floorf( clampedStart.z / scale.z );
	int rowEnd = (int)floorf( clampedEnd.z / scale.z );"#,
        r#"int columns = heightField->columnCount - 1;
	int rows = heightField->rowCount - 1;
	int columnStart = b3HeightFieldCastCell( clampedStart.x, scale.x, columns );
	int columnEnd = b3HeightFieldCastCell( clampedEnd.x, scale.x, columns );
	int rowStart = b3HeightFieldCastCell( clampedStart.z, scale.z, rows );
	int rowEnd = b3HeightFieldCastCell( clampedEnd.z, scale.z, rows );
	if ( columnStart < 0 || columnEnd < 0 || rowStart < 0 || rowEnd < 0 )
	{
		return result;
	}"#),
        (r#"int boxColumnTail = (int)floorf( ( clampedStart.x - 2.0f * signX * shapeExtents.x ) / scale.x );
	int boxRowTail = (int)floorf( ( clampedStart.z - 2.0f * signZ * shapeExtents.z ) / scale.z );"#,
        r#"int boxColumnTail = b3HeightFieldCastCell( clampedStart.x - 2.0 * signX * shapeExtents.x, scale.x, columns );
	int boxRowTail = b3HeightFieldCastCell( clampedStart.z - 2.0 * signZ * shapeExtents.z, scale.z, rows );"#),
        ("boxRowTail = (int)floorf( ( rowIntercept - 2.0f * signZ * shapeExtents.z ) / scale.z );",
         "boxRowTail = b3HeightFieldCastCell( rowIntercept - 2.0 * signZ * shapeExtents.z, scale.z, rows );"),
        ("boxColumnTail = (int)floorf( ( columnIntercept - 2.0f * signX * shapeExtents.x ) / scale.x );",
         "boxColumnTail = b3HeightFieldCastCell( columnIntercept - 2.0 * signX * shapeExtents.x, scale.x, columns );"),
        // Once a clamped axis reaches the last cell, allow the other to finish.
        ("nextFractionX += deltaAlphaX;", "nextFractionX = boxColumnHead == columnEnd ? FLT_MAX : nextFractionX + deltaAlphaX;"),
        ("nextFractionZ += deltaAlphaZ;", "nextFractionZ = boxRowHead == rowEnd ? FLT_MAX : nextFractionZ + deltaAlphaZ;"),
        (r#"int minRow = (int)floorf( aabb.lowerBound.z / scale.z );
	int maxRow = (int)floorf( aabb.upperBound.z / scale.z );
	int minCol = (int)floorf( aabb.lowerBound.x / scale.x );
	int maxCol = (int)floorf( aabb.upperBound.x / scale.x );"#,
        r#"int minRow, maxRow, minCol, maxCol;
	if ( !b3ClampHeightFieldRange( aabb.lowerBound.z, aabb.upperBound.z, scale.z, shape->rowCount - 1, &minRow, &maxRow ) ||
		 !b3ClampHeightFieldRange( aabb.lowerBound.x, aabb.upperBound.x, scale.x, shape->columnCount - 1, &minCol, &maxCol ) )
	{
		return false;
	}"#),
        (r#"int minRow = (int)floorf( bounds.lowerBound.z / scale.z );
	int maxRow = (int)floorf( bounds.upperBound.z / scale.z );
	int minCol = (int)floorf( bounds.lowerBound.x / scale.x );
	int maxCol = (int)floorf( bounds.upperBound.x / scale.x );"#,
        r#"int minRow, maxRow, minCol, maxCol;
	if ( !b3ClampHeightFieldRange( bounds.lowerBound.z, bounds.upperBound.z, scale.z, heightField->rowCount - 1, &minRow, &maxRow ) ||
		 !b3ClampHeightFieldRange( bounds.lowerBound.x, bounds.upperBound.x, scale.x, heightField->columnCount - 1, &minCol, &maxCol ) )
	{
		return;
	}"#),
        (r#"int minRow = (int)floorf( localMinZ / scale.z );
	int maxRow = (int)floorf( localMaxZ / scale.z );
	int minCol = (int)floorf( localMinX / scale.x );
	int maxCol = (int)floorf( localMaxX / scale.x );"#,
        r#"int minRow, maxRow, minCol, maxCol;
	if ( !b3ClampHeightFieldRange( localMinZ, localMaxZ, scale.z, shape->rowCount - 1, &minRow, &maxRow ) ||
		 !b3ClampHeightFieldRange( localMinX, localMaxX, scale.x, shape->columnCount - 1, &minCol, &maxCol ) )
	{
		return 0;
	}"#),
    ]).unwrap();
    assert!(
        !patched.contains("floorf(") && !patched.contains("ceilf("),
        "{}: unreviewed grid conversion",
        original.display()
    );
    patched
}

pub fn prepare_replay_c(original: &Path, source: &str) -> String {
    const ALLOC: &str = "int newCap = need <= INT_MAX / elemSize - 8 ? need + 8 : need;\n\tvoid* grown = b3Alloc( (size_t)newCap * (size_t)elemSize );\n\tif ( *data != NULL )";
    let patched = patch_c_source(
        original,
        source,
        &[],
        &[
            (
                ALLOC,
                r#"int newCap = need <= INT_MAX / elemSize - 8 ? need + 8 : need;
	void* grown = b3Alloc( (size_t)newCap * (size_t)elemSize );
	memset( grown, 0, (size_t)newCap * (size_t)elemSize );
	if ( *data != NULL )"#,
            ),
            (
                "b3RecEnsureHits( rdr, total + planeCount );",
                r#"if ( planeCount > INT_MAX - total )
		{
			rdr->ok = false;
			return;
		}
		b3RecEnsureHits( rdr, total + planeCount );"#,
            ),
            (
                "rdr->hits[total + i].plane = b3RecR_PLANERESULT( rdr );",
                r#"memset( &rdr->hits[total + i], 0, sizeof( b3RecRecordedHit ) );
			rdr->hits[total + i].plane = b3RecR_PLANERESULT( rdr );"#,
            ),
        ],
    )
    .unwrap();
    // The two overlap, two cast and mover-filter dispatchers share this exact write.
    const HIT: &str = "rdr->hits[i].id = b3RecMakeShapeId( rdr, b3RecR_SHAPEID( rdr ) );";
    assert_eq!(
        patched.matches(HIT).count(),
        5,
        "{}: unexpected query dispatchers",
        original.display()
    );
    patched.replace(
        HIT,
        &format!("memset( &rdr->hits[i], 0, sizeof( b3RecRecordedHit ) );\n\t\t{HIT}"),
    )
}

pub fn prepare_recording_c(original: &Path, source: &str) -> String {
    const APPEND: &str = r#"void b3RecBufAppend( b3RecBuffer* buf, const void* data, int size )
{
	if ( size <= 0 )
	{
		return;
	}

	if ( buf->countOnly )
	{
		buf->size += size;
		return;
	}

	if ( buf->size + size > buf->capacity )
	{
		int newCap = buf->capacity * 2;
		if ( newCap < buf->size + size + 64 )
		{
			newCap = buf->size + size + 64;
		}
		if ( buf->data == NULL )
		{
			buf->data = b3Alloc( (size_t)newCap );
		}
		else
		{
			buf->data = b3GrowAlloc( buf->data, buf->capacity, newCap );
		}
		buf->capacity = newCap;
	}

	memcpy( buf->data + buf->size, data, (size_t)size );
	buf->size += size;
}"#;
    const CHECK_PAYLOAD: &str = r#"if ( rec->buffer.size < 0 || payloadSize < 0 || payloadSize >= ( 1 << 24 ) )
	{
		rec->buffer.size = -1;
		return;
	}"#;
    const CHECK_BUFFER: &str = r#"if ( rec->buffer.size < 0 || rec->buffer.data == NULL )
	{
		rec->buffer.size = -1;
		return;
	}"#;
    patch_c_source(original, source, &[], &[
        (APPEND, include_str!("recording_append.inc").trim_end()),
        ("B3_ASSERT( offset >= 0 && offset + 4 <= buf->size );", r#"if ( buf->size < 0 || offset < 0 || offset > buf->size - 4 || buf->data == NULL )
	{
		return;
	}"#),
        ("B3_ASSERT( payloadSize >= 0 && payloadSize < ( 1 << 24 ) );\n\tb3RecW_U8( &rec->buffer, opcode );",
         &format!("{CHECK_PAYLOAD}\n\tb3RecW_U8( &rec->buffer, opcode );")),
        ("int payloadSize = rec->buffer.size - rec->recordStart - 3;\n\tB3_ASSERT( payloadSize >= 0 && payloadSize < ( 1 << 24 ) );",
         &format!(r#"if ( rec->recordStart < 0 || rec->recordStart > rec->buffer.size || rec->buffer.data == NULL )
	{{
		rec->buffer.size = -1;
		return;
	}}
	int payloadSize = rec->buffer.size - rec->recordStart - 3;
	{CHECK_PAYLOAD}"#)),
        ("int registryOffset = rec->buffer.size;\n\tb3RecWriteRegistry( rec );",
         &format!("{CHECK_BUFFER}\n\tint registryOffset = rec->buffer.size;\n\tb3RecWriteRegistry( rec );\n\t{CHECK_BUFFER}")),
        // Never pass a latched negative size to fwrite as a size_t.
        ("if ( recording == NULL || path == NULL )", "if ( recording == NULL || path == NULL || recording->buffer.size < 0 || recording->buffer.data == NULL )"),
    ]).unwrap()
}

pub fn prepare_mesh_c(original: &Path, source: &str) -> String {
    patch_c_source(original, source, &[], &[
        ("#include <stdint.h>", "#include <stdint.h>\n#include <limits.h>"),
        ("size_t offset = ringOffset;", r#"size_t offset = ringOffset;
	b3MeshData* result = NULL;
	size_t byteCount;
	if ( offset > (size_t)INT_MAX )
	{
		goto cleanupRings;
	}"#),
        ("offset += sizeof( b3VertexRing ) + entryCount * sizeof( b3VertexRingEntry );",
         r#"if ( cliffCounts[i] > UINT16_MAX || offset > (size_t)INT_MAX - sizeof( b3VertexRing ) ||
			 (size_t)entryCount > ( (size_t)INT_MAX - offset - sizeof( b3VertexRing ) ) / sizeof( b3VertexRingEntry ) )
		{
			goto cleanupRings;
		}
		offset += sizeof( b3VertexRing ) + entryCount * sizeof( b3VertexRingEntry );"#),
        ("size_t byteCount = ringOffset + b3AlignUp8( offset - ringOffset );\n\tb3MeshData* result = b3Alloc( byteCount );",
         r#"byteCount = ringOffset + b3AlignUp8( offset - ringOffset );
	if ( byteCount > (size_t)INT_MAX )
	{
		goto cleanupRings;
	}
	result = b3Alloc( byteCount );
	if ( result == NULL )
	{
		goto cleanupRings;
	}"#),
        ("memcpy( result, mesh, mesh->byteCount );\n\tb3Free( mesh, mesh->byteCount );", "memcpy( result, mesh, mesh->byteCount );"),
        ("B3_FREE( cliffCounts, int, vertexCount );", "cleanupRings:\n\tb3Free( mesh, mesh->byteCount );\n\tB3_FREE( cliffCounts, int, vertexCount );"),
        (r#"B3_VALIDATE( b3IsNonDegenerate( mesh, minArea ) );
	B3_VALIDATE( b3IsConsistent( mesh ) );

	b3Array_Destroy( tempNodes );
	b3Array_Destroy( primitives );
	b3Array_Destroy( indices );
	b3Array_Destroy( vertices );"#,
        r#"b3Array_Destroy( tempNodes );
	b3Array_Destroy( primitives );
	b3Array_Destroy( indices );
	b3Array_Destroy( vertices );
	if ( mesh == NULL )
	{
		return NULL;
	}

	B3_VALIDATE( b3IsNonDegenerate( mesh, minArea ) );
	B3_VALIDATE( b3IsConsistent( mesh ) );"#),
    ]).unwrap()
}
