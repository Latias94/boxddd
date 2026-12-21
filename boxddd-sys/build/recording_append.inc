void b3RecBufAppend( b3RecBuffer* buf, const void* data, int size )
{
	if ( buf->size < 0 || size == 0 )
	{
		return;
	}
	// A failed child buffer (e.g. a snapshot) propagates its sentinel here.
	if ( size < 0 || (size_t)size > (size_t)INT_MAX - (size_t)buf->size )
	{
		buf->size = -1;
		return;
	}
	size_t need = (size_t)buf->size + (size_t)size;
	if ( buf->countOnly )
	{
		buf->size = (int)need;
		return;
	}

	if ( need > (size_t)buf->capacity )
	{
		size_t capacity = (size_t)buf->capacity;
		size_t newCap = capacity <= (size_t)INT_MAX / 2 ? capacity * 2 : (size_t)INT_MAX;
		size_t padded = need <= (size_t)INT_MAX - 64 ? need + 64 : (size_t)INT_MAX;
		if ( newCap < padded )
		{
			newCap = padded;
		}
		uint8_t* grown = b3Alloc( newCap );
		if ( grown == NULL )
		{
			buf->size = -1;
			return;
		}
		if ( buf->data != NULL )
		{
			memcpy( grown, buf->data, (size_t)buf->size );
			b3Free( buf->data, capacity );
		}
		buf->data = grown;
		buf->capacity = (int)newCap;
	}
	if ( buf->data == NULL )
	{
		buf->size = -1;
		return;
	}
	memcpy( buf->data + buf->size, data, (size_t)size );
	buf->size = (int)need;
}
